//! Metadata-First Multi-Layer OCI Virtual Stitcher (`#no_std + alloc`, zero file data copy).
//!
//! - Streams OCI `tar` layers in bottom-to-top order;
//! - Resolves OCI single-entry whiteouts (`.wh.<name>`), opaque directory whiteouts
//!   (`.wh..wh..opq`), and `usrmerge` directory symlinks (`bin -> usr/bin`);
//! - Splits regular file payloads into 4 KiB blocks or up to 64 KiB LZ4 `BIG_PCLUSTER` extents
//!   and stores them directly into [`CasClusterStore`] (achieving cluster-level BLAKE3
//!   deduplication across layers and across independent OCI images);
//! - Supports synthesis-time non-invasive virtual file injection (`/sbin/sos-init`) and
//!   `skip_existing = true` Distroless `/bin/sh` automatic fallback layering.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use lore_store::{Hash, Repo, StoreBackend};

use crate::lz4::compress_block;
use crate::tar::{normalize_tar_path, parse_tar_layer, IngestQuota, TarEntryKind};
use crate::OciError;

/// Standard EROFS logical block size (`4 KiB`).
pub const EROFS_BLKSIZ: usize = 4096;
/// Maximum logical 4 KiB blocks grouped into one `BIG_PCLUSTER` (`16 * 4 KiB = 64 KiB`).
pub const MAX_PCLUSTER_BLKS: usize = 16;
/// Maximum symlink traversal hops when resolving `usrmerge` ancestor symlinks.
pub const MAX_SYMLINK_HOPS: usize = 8;

/// Zero-sized compile-time layout witness shared with `erofs.rs`.
pub struct ErofsBlkConsts;

/// Content-addressed cluster store abstraction decoupling OCI ingestion from concrete storage IPC.
pub trait CasClusterStore {
    /// Store a 4 KiB raw block or LZ4 compressed cluster in CAS, returning `(hash, is_new)`.
    fn put_cluster(&mut self, bytes: &[u8]) -> Result<(Hash, bool), OciError>;
    /// Fetch and integrity-verify a stored cluster by its BLAKE3 `Hash`.
    fn get_cluster(&self, hash: &Hash) -> Result<Vec<u8>, OciError>;
}

impl<B: StoreBackend> CasClusterStore for Repo<B> {
    fn put_cluster(&mut self, bytes: &[u8]) -> Result<(Hash, bool), OciError> {
        self.put_raw_chunk(bytes).map_err(|_| OciError::CasBackend)
    }

    fn get_cluster(&self, hash: &Hash) -> Result<Vec<u8>, OciError> {
        self.get_raw_chunk(hash).map_err(|_| OciError::CasBackend)
    }
}

/// Reference to one content-addressed data cluster backing `[0..vblk_count)` logical 4 KiB blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterRef {
    pub vblk_count: u16,
    pub compressed: bool,
    pub raw_len: u32,
    pub stored_len: u32,
    pub cas_hash: Hash,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StitchedKind {
    Dir,
    Symlink { target: String },
    File { size: u64, clusters: Vec<ClusterRef> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StitchedEntry {
    pub mode: u16,
    pub mtime: u64,
    pub layer_idx: u32,
    pub kind: StitchedKind,
}

/// Options controlling multi-layer OCI ingestion and EROFS synthesis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OciIngestOptions {
    pub quota: IngestQuota,
    /// Compress file data into up to 64 KiB LZ4 `BIG_PCLUSTER` extents when space is saved.
    pub enable_lz4: bool,
}

impl Default for OciIngestOptions {
    fn default() -> Self {
        Self {
            quota: IngestQuota::default(),
            enable_lz4: true,
        }
    }
}

/// Synthetic fallback file/symlink specification for `skip_existing = true` Distroless padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FallbackItem<'a> {
    Dir { path: &'a str, mode: u16 },
    File { path: &'a str, mode: u16, data: &'a [u8] },
    Symlink { path: &'a str, target: &'a str },
}

/// Multi-layer metadata-only virtual stitcher.
pub struct OciStitcher {
    pub options: OciIngestOptions,
    pub entries: BTreeMap<String, StitchedEntry>,
    pub current_layer: u32,
    pub cumulative_bytes: u64,
    pub unique_clusters: u32,
    pub dedup_clusters: u32,
    pub raw_data_bytes: u64,
    pub stored_data_bytes: u64,
    pub fallback_applied: bool,
}

impl OciStitcher {
    pub fn new(options: OciIngestOptions) -> Self {
        let mut entries = BTreeMap::new();
        entries.insert(
            String::new(),
            StitchedEntry {
                mode: 0o755,
                mtime: 0,
                layer_idx: 0,
                kind: StitchedKind::Dir,
            },
        );
        Self {
            options,
            entries,
            current_layer: 0,
            cumulative_bytes: 0,
            unique_clusters: 0,
            dedup_clusters: 0,
            raw_data_bytes: 0,
            stored_data_bytes: 0,
            fallback_applied: false,
        }
    }

    fn check_inode_quota(&self, path: &str) -> Result<(), OciError> {
        if !self.entries.contains_key(path) && self.entries.len() >= self.options.quota.max_inodes {
            return Err(OciError::QuotaExceeded("max inodes"));
        }
        Ok(())
    }

    /// Resolve a relative target path against a directory `base_dir`, rejecting `..` root escapes.
    pub fn resolve_rel_against(base_dir: &str, target: &str, max_len: usize) -> Result<String, OciError> {
        if target.as_bytes().contains(&0) {
            return Err(OciError::UnsafePath);
        }
        let mut stack: Vec<&str> = if target.starts_with('/') || base_dir.is_empty() {
            Vec::new()
        } else {
            base_dir.split('/').filter(|s| !s.is_empty()).collect()
        };
        for comp in target.split('/') {
            if comp.is_empty() || comp == "." {
                continue;
            }
            if comp == ".." {
                if stack.pop().is_none() {
                    return Err(OciError::UnsafePath);
                }
            } else {
                stack.push(comp);
            }
        }
        let joined = stack.join("/");
        if joined.len() > max_len {
            return Err(OciError::QuotaExceeded("resolved symlink path length"));
        }
        Ok(joined)
    }

    /// Resolve `usrmerge`-style ancestor directory symlinks (`bin/sh` where `bin -> usr/bin`
    /// points to an existing directory), keeping the final leaf component untouched.
    fn resolve_parent_chain(&self, rel_path: &str) -> Result<String, OciError> {
        if rel_path.is_empty() {
            return Ok(String::new());
        }
        let comps: Vec<&str> = rel_path.split('/').collect();
        if comps.len() <= 1 {
            return Ok(String::from(rel_path));
        }
        let mut cur = String::new();
        let mut hops = 0usize;
        for &comp in &comps[..comps.len() - 1] {
            let candidate = if cur.is_empty() {
                String::from(comp)
            } else {
                alloc::format!("{cur}/{comp}")
            };
            if let Some(StitchedEntry {
                kind: StitchedKind::Symlink { target },
                ..
            }) = self.entries.get(&candidate)
            {
                hops += 1;
                if hops > MAX_SYMLINK_HOPS {
                    return Err(OciError::SymlinkLoop);
                }
                cur = Self::resolve_rel_against(&cur, target, self.options.quota.max_path_len)?;
            } else {
                cur = candidate;
            }
        }
        let leaf = comps[comps.len() - 1];
        if cur.is_empty() {
            Ok(String::from(leaf))
        } else {
            let out = alloc::format!("{cur}/{leaf}");
            if out.len() > self.options.quota.max_path_len {
                return Err(OciError::QuotaExceeded("path length"));
            }
            Ok(out)
        }
    }

    fn ensure_ancestor_dirs(&mut self, rel_path: &str) -> Result<(), OciError> {
        let Some((parent_dir, _)) = rel_path.rsplit_once('/') else {
            return Ok(());
        };
        let mut prefix = String::new();
        for comp in parent_dir.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(comp);
            let replace_non_dir = self
                .entries
                .get(&prefix)
                .is_some_and(|e| !matches!(e.kind, StitchedKind::Dir));
            if replace_non_dir || !self.entries.contains_key(&prefix) {
                self.check_inode_quota(&prefix)?;
                self.entries.insert(
                    prefix.clone(),
                    StitchedEntry {
                        mode: 0o755,
                        mtime: 0,
                        layer_idx: self.current_layer,
                        kind: StitchedKind::Dir,
                    },
                );
            }
        }
        Ok(())
    }

    fn remove_subtree(&mut self, target: &str) {
        if target.is_empty() {
            return;
        }
        let prefix = alloc::format!("{target}/");
        self.entries
            .retain(|k, _| k != target && !k.starts_with(&prefix));
    }

    fn remove_subtree_below_current_layer(&mut self, target: &str) {
        if target.is_empty() {
            return;
        }
        let cur_layer = self.current_layer;
        let prefix = alloc::format!("{target}/");
        self.entries.retain(|k, v| {
            v.layer_idx == cur_layer || (k != target && !k.starts_with(&prefix))
        });
    }

    fn apply_opaque_whiteout(&mut self, dir: &str) {
        let cur_layer = self.current_layer;
        if dir.is_empty() {
            self.entries
                .retain(|k, v| k.is_empty() || v.layer_idx == cur_layer);
        } else {
            let prefix = alloc::format!("{dir}/");
            self.entries
                .retain(|k, v| !k.starts_with(&prefix) || v.layer_idx == cur_layer);
        }
    }

    fn store_file_clusters<S: CasClusterStore>(
        &mut self,
        store: &mut S,
        data: &[u8],
    ) -> Result<Vec<ClusterRef>, OciError> {
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let chunk_cap = if self.options.enable_lz4 {
            MAX_PCLUSTER_BLKS * EROFS_BLKSIZ
        } else {
            EROFS_BLKSIZ
        };
        let mut clusters = Vec::new();
        for slice in data.chunks(chunk_cap) {
            let vblks = slice.len().div_ceil(EROFS_BLKSIZ) as u16;
            self.raw_data_bytes += slice.len() as u64;

            if self.options.enable_lz4 {
                let comp = compress_block(slice);
                // Store compressed LZ4 cluster whenever it strictly shrinks payload bytes.
                if comp.len() + 32 < slice.len() {
                    let (hash, is_new) = store.put_cluster(&comp)?;
                    if is_new {
                        self.unique_clusters += 1;
                        self.stored_data_bytes += comp.len() as u64;
                    } else {
                        self.dedup_clusters += 1;
                    }
                    clusters.push(ClusterRef {
                        vblk_count: vblks,
                        compressed: true,
                        raw_len: slice.len() as u32,
                        stored_len: comp.len() as u32,
                        cas_hash: hash,
                    });
                    continue;
                }
            }

            // Uncompressed fallback: store per-4KiB raw logical blocks for O(1) random block reads.
            for blk in slice.chunks(EROFS_BLKSIZ) {
                let (hash, is_new) = store.put_cluster(blk)?;
                if is_new {
                    self.unique_clusters += 1;
                    self.stored_data_bytes += blk.len() as u64;
                } else {
                    self.dedup_clusters += 1;
                }
                clusters.push(ClusterRef {
                    vblk_count: 1,
                    compressed: false,
                    raw_len: blk.len() as u32,
                    stored_len: blk.len() as u32,
                    cas_hash: hash,
                });
            }
        }
        Ok(clusters)
    }

    /// Stream and apply one uncompressed OCI `tar` layer onto the stitched virtual rootfs.
    pub fn ingest_tar_layer<S: CasClusterStore>(
        &mut self,
        store: &mut S,
        tar_bytes: &[u8],
    ) -> Result<(), OciError> {
        self.current_layer = self.current_layer.saturating_add(1);
        let quota = self.options.quota;
        let mut cum = self.cumulative_bytes;

        let res = parse_tar_layer(tar_bytes, &quota, &mut cum, |entry| {
            if entry.rel_path.is_empty() {
                if let Some(root) = self.entries.get_mut("") {
                    root.mode = entry.mode;
                    root.mtime = entry.mtime;
                }
                return Ok(());
            }

            let resolved = self.resolve_parent_chain(&entry.rel_path)?;
            let (parent_dir, leaf) = match resolved.rsplit_once('/') {
                Some((p, l)) => (p, l),
                None => ("", resolved.as_str()),
            };

            if leaf == ".wh..wh..opq" {
                self.apply_opaque_whiteout(parent_dir);
                return Ok(());
            }
            if let Some(wh_target) = leaf.strip_prefix(".wh.") {
                if wh_target.is_empty() {
                    return Err(OciError::MalformedTar);
                }
                let victim = if parent_dir.is_empty() {
                    String::from(wh_target)
                } else {
                    alloc::format!("{parent_dir}/{wh_target}")
                };
                self.remove_subtree_below_current_layer(&victim);
                return Ok(());
            }

            match entry.kind {
                TarEntryKind::Directory => {
                    // Preserve existing `usrmerge` directory symlink (`bin -> usr/bin`) if a tar
                    // layer emits a redundant `bin/` directory entry without a prior `.wh.bin`.
                    if let Some(StitchedEntry {
                        kind: StitchedKind::Symlink { target },
                        ..
                    }) = self.entries.get(&resolved).cloned()
                    {
                        let target_path =
                            Self::resolve_rel_against(parent_dir, &target, quota.max_path_len)?;
                        if self
                            .entries
                            .get(&target_path)
                            .is_some_and(|e| matches!(e.kind, StitchedKind::Dir))
                        {
                            return Ok(());
                        }
                    }
                    self.ensure_ancestor_dirs(&resolved)?;
                    let was_non_dir = self
                        .entries
                        .get(&resolved)
                        .is_some_and(|e| !matches!(e.kind, StitchedKind::Dir));
                    if was_non_dir {
                        self.remove_subtree(&resolved);
                    }
                    self.check_inode_quota(&resolved)?;
                    self.entries.insert(
                        resolved,
                        StitchedEntry {
                            mode: entry.mode,
                            mtime: entry.mtime,
                            layer_idx: self.current_layer,
                            kind: StitchedKind::Dir,
                        },
                    );
                }
                TarEntryKind::Symlink(target) => {
                    self.ensure_ancestor_dirs(&resolved)?;
                    self.remove_subtree(&resolved);
                    self.check_inode_quota(&resolved)?;
                    self.entries.insert(
                        resolved,
                        StitchedEntry {
                            mode: 0o777,
                            mtime: entry.mtime,
                            layer_idx: self.current_layer,
                            kind: StitchedKind::Symlink { target },
                        },
                    );
                }
                TarEntryKind::HardLink(target_raw) => {
                    let target_resolved = self.resolve_parent_chain(&target_raw)?;
                    let Some(target_entry) = self.entries.get(&target_resolved).cloned() else {
                        return Err(OciError::NotFound);
                    };
                    if matches!(target_entry.kind, StitchedKind::Dir) {
                        return Err(OciError::MalformedTar);
                    }
                    self.ensure_ancestor_dirs(&resolved)?;
                    self.remove_subtree(&resolved);
                    self.check_inode_quota(&resolved)?;
                    self.entries.insert(
                        resolved,
                        StitchedEntry {
                            layer_idx: self.current_layer,
                            ..target_entry
                        },
                    );
                }
                TarEntryKind::Regular(bytes) => {
                    self.ensure_ancestor_dirs(&resolved)?;
                    self.remove_subtree(&resolved);
                    self.check_inode_quota(&resolved)?;
                    let clusters = self.store_file_clusters(store, bytes)?;
                    self.entries.insert(
                        resolved,
                        StitchedEntry {
                            mode: entry.mode,
                            mtime: entry.mtime,
                            layer_idx: self.current_layer,
                            kind: StitchedKind::File {
                                size: bytes.len() as u64,
                                clusters,
                            },
                        },
                    );
                }
            }
            Ok(())
        });

        self.cumulative_bytes = cum;
        res
    }

    /// Check whether a guest path (resolving `usrmerge` ancestor symlinks and leaf symlink) exists.
    pub fn has_path(&self, guest_path: &str) -> bool {
        let Ok(norm) = normalize_tar_path(guest_path, self.options.quota.max_path_len) else {
            return false;
        };
        let Ok(resolved) = self.resolve_parent_chain(&norm) else {
            return false;
        };
        let mut cur = resolved;
        for _ in 0..=MAX_SYMLINK_HOPS {
            match self.entries.get(&cur) {
                Some(StitchedEntry {
                    kind: StitchedKind::Symlink { target },
                    ..
                }) => {
                    let parent = cur.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                    let Ok(next) =
                        Self::resolve_rel_against(parent, target, self.options.quota.max_path_len)
                    else {
                        return false;
                    };
                    cur = next;
                }
                Some(_) => return true,
                None => return false,
            }
        }
        false
    }

    /// Synthesis-time non-invasive virtual file injection (e.g. `/sbin/sos-init` or env scripts).
    pub fn inject_virtual_file<S: CasClusterStore>(
        &mut self,
        store: &mut S,
        guest_path: &str,
        mode: u16,
        data: &[u8],
    ) -> Result<(), OciError> {
        let norm = normalize_tar_path(guest_path, self.options.quota.max_path_len)?;
        if norm.is_empty() {
            return Err(OciError::UnsafePath);
        }
        let resolved = self.resolve_parent_chain(&norm)?;
        self.ensure_ancestor_dirs(&resolved)?;
        self.remove_subtree(&resolved);
        self.check_inode_quota(&resolved)?;
        let clusters = self.store_file_clusters(store, data)?;
        self.entries.insert(
            resolved,
            StitchedEntry {
                mode,
                mtime: 0,
                layer_idx: self.current_layer.saturating_add(1),
                kind: StitchedKind::File {
                    size: data.len() as u64,
                    clusters,
                },
            },
        );
        Ok(())
    }

    /// Distroless / `FROM scratch` fallback padding: if `bin/sh` is absent, injects `items`
    /// with `skip_existing = true` so upstream files and symlinks are never overwritten.
    pub fn ensure_distroless_fallback<S: CasClusterStore>(
        &mut self,
        store: &mut S,
        items: &[FallbackItem<'_>],
    ) -> Result<bool, OciError> {
        if self.has_path("bin/sh") || items.is_empty() {
            return Ok(false);
        }
        for item in items {
            match *item {
                FallbackItem::Dir { path, mode } => {
                    let norm = normalize_tar_path(path, self.options.quota.max_path_len)?;
                    let resolved = self.resolve_parent_chain(&norm)?;
                    if !self.entries.contains_key(&resolved) {
                        self.ensure_ancestor_dirs(&resolved)?;
                        self.check_inode_quota(&resolved)?;
                        self.entries.insert(
                            resolved,
                            StitchedEntry {
                                mode,
                                mtime: 0,
                                layer_idx: 0,
                                kind: StitchedKind::Dir,
                            },
                        );
                    }
                }
                FallbackItem::File { path, mode, data } => {
                    let norm = normalize_tar_path(path, self.options.quota.max_path_len)?;
                    let resolved = self.resolve_parent_chain(&norm)?;
                    if !self.entries.contains_key(&resolved) {
                        self.ensure_ancestor_dirs(&resolved)?;
                        self.check_inode_quota(&resolved)?;
                        let clusters = self.store_file_clusters(store, data)?;
                        self.entries.insert(
                            resolved,
                            StitchedEntry {
                                mode,
                                mtime: 0,
                                layer_idx: 0,
                                kind: StitchedKind::File {
                                    size: data.len() as u64,
                                    clusters,
                                },
                            },
                        );
                    }
                }
                FallbackItem::Symlink { path, target } => {
                    let norm = normalize_tar_path(path, self.options.quota.max_path_len)?;
                    let resolved = self.resolve_parent_chain(&norm)?;
                    if !self.entries.contains_key(&resolved) {
                        self.ensure_ancestor_dirs(&resolved)?;
                        self.check_inode_quota(&resolved)?;
                        self.entries.insert(
                            resolved,
                            StitchedEntry {
                                mode: 0o777,
                                mtime: 0,
                                layer_idx: 0,
                                kind: StitchedKind::Symlink {
                                    target: String::from(target),
                                },
                            },
                        );
                    }
                }
            }
        }
        self.fallback_applied = true;
        Ok(true)
    }
}
