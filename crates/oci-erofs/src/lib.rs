//! `oci-erofs` —— Phase 3 E3 纯 `#![no_std] + alloc` 零外部压缩库依赖的
//! `OCI Tar -> LZ4 + EROFS v1 前置元数据头 + Lore CAS 簇级去重与稀疏按需物化` 引擎。
//!
//! 对齐 `docs/research/linux-workspace-oci.md` §3–§4 架构规范：
//! - [`lz4`]：纯 Rust 零依赖标准 LZ4 原始块压缩/解压器（16 KiB 哈希表置于堆上，零栈膨胀）；
//! - [`tar`]：单遍流式 POSIX USTAR / PAX / GNU Tar 解析器，内建防解压炸弹与路径穿越配额防线；
//! - [`stitch`]：多层元数据前置虚拟拼接（零文件数据拷贝，原位消解 `.wh.<name>` / `.wh..wh..opq`、保留
//!   `usrmerge` 目录软链、支持无侵入虚拟文件注入与 Distroless `/bin/sh` 自动兜底），数据簇直接按
//!   4 KiB 明文块或 64 KiB LZ4 `BIG_PCLUSTER` 存入 `Lore CAS`（跨镜像 BLAKE3 去重）；
//! - [`erofs`]：生成符合 Linux `erofs_fs.h`（`0xE0F5_E1E2`）的前置 EROFS v1 元数据头与自校验
//!   `SOSOCI\0\x01` 清单，提供 $O(\log N)$ 目录二分检索与单文件按需稀疏检出 [`ErofsReader`]。

#![no_std]

extern crate alloc;

pub mod erofs;
pub mod lz4;
pub mod stitch;
pub mod tar;

pub use erofs::{
    DecodedCompactInode, ErofsFileType, ErofsReader, OciErofsManifest, OciIngestSummary,
    VirtualBlkExtent, EROFS_DIRENT_SIZE, EROFS_FEATURE_INCOMPAT_BIG_PCLUSTER,
    EROFS_INODE_FLAT_INLINE, EROFS_INODE_FLAT_PLAIN, EROFS_INODE_SLOT_SIZE, EROFS_SUPER_MAGIC_V1,
    EROFS_SUPER_OFFSET, EXTENT_FLAG_LZ4, MANIFEST_FLAG_FALLBACK, MANIFEST_FLAG_LZ4,
};
pub use lz4::{compress_block, decompress_block, decompress_into};
pub use stitch::{
    CasClusterStore, ClusterRef, FallbackItem, OciIngestOptions, OciStitcher, StitchedEntry,
    StitchedKind, EROFS_BLKSIZ, MAX_PCLUSTER_BLKS, MAX_SYMLINK_HOPS,
};
pub use tar::{normalize_tar_path, parse_tar_layer, IngestQuota, TarBuilder, TarEntry, TarEntryKind};

/// Compile-time layout assertions inside `stitch`.
pub(crate) mod consts_check {
    use super::*;
    const _: () = assert!(EROFS_BLKSIZ == 4096);
    const _: () = assert!(EROFS_SUPER_OFFSET + 128 <= EROFS_BLKSIZ);
    const _: () = assert!(EROFS_INODE_SLOT_SIZE == 32);
    const _: () = assert!(EROFS_DIRENT_SIZE == 12);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OciError {
    MalformedTar,
    UnsafePath,
    QuotaExceeded(&'static str),
    CorruptLz4,
    CorruptManifest,
    SymlinkLoop,
    NotFound,
    NotADirectory,
    IsADirectory,
    CasBackend,
}

/// Convenience helper used internally by `erofs.rs`.
impl stitch::ErofsBlkConsts {
    pub const CHECK: () = ();
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use core::cell::Cell;
    use lore_store::{Hash, MemBackend, Repo};

    /// Wrapper around `Repo<MemBackend>` tracking exact `get_cluster` calls to prove sparse reads!
    struct CountingCasStore {
        repo: Repo<MemBackend>,
        fetches: Cell<usize>,
    }

    impl CountingCasStore {
        fn new() -> Self {
            Self {
                repo: Repo::new(MemBackend::new()),
                fetches: Cell::new(0),
            }
        }
    }

    impl CasClusterStore for CountingCasStore {
        fn put_cluster(&mut self, bytes: &[u8]) -> Result<(Hash, bool), OciError> {
            self.repo.put_cluster(bytes)
        }

        fn get_cluster(&self, hash: &Hash) -> Result<Vec<u8>, OciError> {
            self.fetches.set(self.fetches.get() + 1);
            self.repo.get_cluster(hash)
        }
    }

    #[test]
    fn lz4_roundtrip_compressible_incompressible_and_corrupt_bounds() {
        let mut data = Vec::new();
        for i in 0..20_000usize {
            data.extend_from_slice(b"ScriptOS-EROFS-LZ4-BIG-PCLUSTER-");
            data.push((i & 0xFF) as u8);
        }
        let comp = compress_block(&data);
        assert!(comp.len() * 4 < data.len());
        let decomp = decompress_block(&comp, data.len()).unwrap();
        assert_eq!(decomp, data);

        // Zero-offset malicious payload must fail closed without panic.
        assert_eq!(
            decompress_block(&[0x10, b'A', 0x00, 0x00], 8),
            Err(OciError::CorruptLz4)
        );
    }

    #[test]
    fn multilayer_whiteout_usrmerge_dedup_injection_distroless_and_sparse_read() {
        let mut store = CountingCasStore::new();
        let shared_lib = b"ELF-SHARED-LIBC-CLUSTER-".repeat(600); // ~14.4 KiB compressible
        let cold_blob = b"COLD-ASSET-NEVER-READ-ON-BOOT-".repeat(800); // ~24 KiB

        // Layer 1: usrmerge `bin -> usr/bin`, `usr/lib/libc.so`, `etc/old.conf`, `var/cache/a`
        let mut l1 = TarBuilder::new();
        l1.add_dir("usr", 0o755)
            .add_dir("usr/bin", 0o755)
            .add_dir("usr/lib", 0o755)
            .add_symlink("bin", "usr/bin")
            .add_file("usr/lib/libc.so", 0o755, &shared_lib)
            .add_file("opt/cold.dat", 0o644, &cold_blob)
            .add_file("etc/old.conf", 0o644, b"legacy=1\n")
            .add_file("var/cache/stale1", 0o644, b"stale1")
            .add_file("var/cache/stale2", 0o644, b"stale2");
        let l1_tar = l1.finish();

        // Layer 2: `.wh.old.conf`, `.wh..wh..opq` in `var/cache` + new `var/cache/fresh`,
        // writes `bin/app` (must follow `bin -> usr/bin` to `usr/bin/app`!), and a second copy of `shared_lib`!
        let mut l2 = TarBuilder::new();
        l2.add_whiteout("etc", "old.conf")
            .add_opaque_whiteout("var/cache")
            .add_file("var/cache/fresh", 0o644, b"fresh-only")
            .add_dir("bin", 0o755)
            .add_file("bin/app", 0o755, b"#!/bin/sh\necho app\n")
            .add_file("usr/lib/libc-copy.so", 0o755, &shared_lib);
        let l2_tar = l2.finish();

        let mut stitcher = OciStitcher::new(OciIngestOptions::default());
        stitcher.ingest_tar_layer(&mut store, &l1_tar).unwrap();
        stitcher.ingest_tar_layer(&mut store, &l2_tar).unwrap();

        // Cross-file / cross-layer BLAKE3 cluster deduplication must have triggered!
        assert!(stitcher.dedup_clusters >= 1);

        // Non-invasive virtual file injection (`/sbin/sos-init`) & Distroless fallback (`/bin/sh` missing!).
        stitcher
            .inject_virtual_file(&mut store, "/sbin/sos-init", 0o755, b"SOS-INIT-AGENT")
            .unwrap();
        let fallback_applied = stitcher
            .ensure_distroless_fallback(
                &mut store,
                &[
                    FallbackItem::File {
                        path: "usr/bin/busybox",
                        mode: 0o755,
                        data: b"BUSYBOX-RISCV64-STATIC",
                    },
                    FallbackItem::Symlink {
                        path: "usr/bin/sh",
                        target: "busybox",
                    },
                    // Must NOT overwrite existing `usr/bin/app` (`skip_existing = true`)!
                    FallbackItem::File {
                        path: "usr/bin/app",
                        mode: 0o755,
                        data: b"OVERWRITTEN-BAD",
                    },
                ],
            )
            .unwrap();
        assert!(fallback_applied);
        assert!(stitcher.has_path("bin/sh"));

        let manifest = stitcher.build_manifest().unwrap();
        let wire = manifest.encode();
        let decoded = OciErofsManifest::decode(&wire).unwrap();
        assert_eq!(decoded, manifest);

        let reader = ErofsReader::new(&decoded).unwrap();
        // Verify whiteout & opaque directory resolution:
        assert_eq!(reader.lookup_path("/etc/old.conf").unwrap_err(), OciError::NotFound);
        assert_eq!(reader.lookup_path("/var/cache/stale1").unwrap_err(), OciError::NotFound);
        assert_eq!(
            reader.read_file_sparse("/var/cache/fresh", &store).unwrap(),
            b"fresh-only"
        );
        // Verify `usrmerge` `bin -> usr/bin` + Distroless `sh -> busybox` multi-hop symlink resolution:
        assert_eq!(
            reader.read_file_sparse("/bin/app", &store).unwrap(),
            b"#!/bin/sh\necho app\n"
        );
        assert_eq!(
            reader.read_file_sparse("/bin/sh", &store).unwrap(),
            b"BUSYBOX-RISCV64-STATIC"
        );
        assert_eq!(
            reader.read_file_sparse("/sbin/sos-init", &store).unwrap(),
            b"SOS-INIT-AGENT"
        );

        // Verify sparse cold-read: reading `/usr/lib/libc.so` fetches ONLY 1 compressed cluster
        // and NEVER fetches `/opt/cold.dat`!
        store.fetches.set(0);
        let got_lib = reader.read_file_sparse("/usr/lib/libc.so", &store).unwrap();
        assert_eq!(got_lib, shared_lib);
        assert_eq!(store.fetches.get(), 1);
    }

    #[test]
    fn lore_gc_preserves_referenced_oci_clusters_and_reclaims_after_manifest_unlink() {
        use lore_store::WorkspaceOverlay;

        let mut repo = Repo::new(MemBackend::new());
        let mut l1 = TarBuilder::new();
        let big_payload = b"OCI-CLUSTER-PINNED-BY-LORE-GC-".repeat(512);
        l1.add_file("app/payload.bin", 0o644, &big_payload);
        let tar = l1.finish();

        let mut stitcher = OciStitcher::new(OciIngestOptions::default());
        stitcher.ingest_tar_layer(&mut repo, &tar).unwrap();
        let manifest = stitcher.build_manifest().unwrap();
        let wire = manifest.encode();

        // Save `.ocim` manifest inside `/data/app.ocim` on `main` branch and run `gc_and_compact`!
        let mut ov = WorkspaceOverlay::mount(0, &repo, Hash::ZERO).unwrap();
        ov.mkdir("/data", 1).unwrap();
        ov.write("/data/app.ocim", &wire, 1).unwrap();
        ov.commit(&mut repo).unwrap();

        let gc1 = repo.gc_and_compact().unwrap();
        assert!(gc1.live_objects >= 4);

        // Cluster must STILL be readable after GC!
        let reader = ErofsReader::new(&manifest).unwrap();
        assert_eq!(
            reader.read_file_sparse("/app/payload.bin", &repo).unwrap(),
            big_payload
        );

        // Now unlink `/data/app.ocim`, commit, and run `gc_and_compact`: orphaned OCI clusters MUST be reclaimed!
        let root_after = repo.fs_root("main").unwrap();
        let mut ov2 = WorkspaceOverlay::mount(0, &repo, root_after).unwrap();
        ov2.unlink("/data/app.ocim", 2).unwrap();
        ov2.commit(&mut repo).unwrap();

        let gc2 = repo.gc_and_compact().unwrap();
        assert!(gc2.reclaimed_objects >= 2);
        assert!(reader.read_file_sparse("/app/payload.bin", &repo).is_err());
    }

    #[test]
    fn rejects_path_traversal_and_quota_bombs() {
        let mut bad = TarBuilder::new();
        bad.add_file("../escape", 0o644, b"nope");
        let bad_tar = bad.finish();
        let mut repo = Repo::new(MemBackend::new());
        let mut stitcher = OciStitcher::new(OciIngestOptions::default());
        assert_eq!(
            stitcher.ingest_tar_layer(&mut repo, &bad_tar),
            Err(OciError::UnsafePath)
        );

        let mut bomb = TarBuilder::new();
        bomb.add_file("big.bin", 0o644, &[0xAB; 2048]);
        let bomb_tar = bomb.finish();
        let mut tight = OciIngestOptions::default();
        tight.quota.max_file_bytes = 1024;
        let mut stitcher2 = OciStitcher::new(tight);
        assert_eq!(
            stitcher2.ingest_tar_layer(&mut repo, &bomb_tar),
            Err(OciError::QuotaExceeded("single file bytes"))
        );

        // Reverse-order same-layer `.wh.<name>` and `.wh..wh..opq` must hide ONLY lower layers,
        // preserving sibling/replacement files added earlier inside the current layer (OCI Image Spec v1.1).
        let mut base = TarBuilder::new();
        base.add_file("etc/replace.conf", 0o644, b"old-v1")
            .add_file("var/cache/old.dat", 0o644, b"old-cache");
        let base_tar = base.finish();

        let mut top = TarBuilder::new();
        top.add_file("etc/replace.conf", 0o644, b"new-v2")
            .add_whiteout("etc", "replace.conf")
            .add_file("var/cache/new.dat", 0o644, b"new-cache")
            .add_opaque_whiteout("var/cache");
        let top_tar = top.finish();

        let mut stitcher3 = OciStitcher::new(OciIngestOptions::default());
        stitcher3.ingest_tar_layer(&mut repo, &base_tar).unwrap();
        stitcher3.ingest_tar_layer(&mut repo, &top_tar).unwrap();
        let manifest3 = stitcher3.build_manifest().unwrap();
        let reader3 = ErofsReader::new(&manifest3).unwrap();
        assert_eq!(
            reader3.read_file_sparse("/etc/replace.conf", &repo).unwrap(),
            b"new-v2"
        );
        assert_eq!(
            reader3.lookup_path("/var/cache/old.dat").unwrap_err(),
            OciError::NotFound
        );
        assert_eq!(
            reader3.read_file_sparse("/var/cache/new.dat", &repo).unwrap(),
            b"new-cache"
        );
    }
}
