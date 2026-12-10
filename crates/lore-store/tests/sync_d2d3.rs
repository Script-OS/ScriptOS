//! Phase 2.3 (D2 + D3) 宿主端全链路测试：
//! 1. `SyncClass` 最长前缀匹配、子路径覆盖、`/pkg*` 恒定排除、`SegmentBackend` 崩溃安全与冷重启回放；
//! 2. `workspace-archive`（`SOSARC\0\x01`）隐私过滤导出、单比特篡改零污染拒绝、二次导入 100% CAS 去重；
//! 3. 基于真实 `crates/net::SimulatedChannel` 的双节点增量 BLAKE3 CAS 同步（首同步全量 + 单文件修改仅传增量）；
//! 4. 低速与高速 `SimulatedChannel` 实测 `ChannelMetrics::throughput_bps()` 驱动 `adaptive_batch_bytes` 分档；
//! 5. 跨节点并发 `.lww` 确定性收敛（含同时间戳对称收敛）与非 `.lww` 冲突结构化报告；
//! 6. 篡改/缺失对象的增量包拒绝且零污染节点 B 的 CAS 与分支指针，及 `shadow/*` 只读禁检出语义。

use core::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;

use lore_store::segment::{SectorIo, SegmentBackend};
use lore_store::{
    adaptive_batch_bytes, apply_delta, build_advertisement, compute_want_list,
    compute_want_list_against_branch, encode_delta, export_archive, import_archive, BackendError,
    Error, FsError, MemBackend, Repo, SyncClass, SyncProgress, WorkspaceOverlay, ARCHIVE_MAGIC,
    BATCH_HIGH_BYTES, BATCH_LOW_BYTES, BATCH_MID_BYTES, DELTA_MAGIC,
};
use net::channel::{ChannelError, TICKS_PER_SEC};
use net::simulated::{SimulatedChannel, SIM_FRAME_MAX, SIM_QUEUE_CAP};

#[derive(Clone)]
struct Disk(Rc<Medium>);

struct Medium {
    sectors: RefCell<Vec<[u8; 512]>>,
    writes: Cell<usize>,
    cut: Cell<Option<(usize, usize)>>,
}

impl Disk {
    fn blank(n: usize) -> Self {
        Self::from_image(vec![[0; 512]; n])
    }

    fn from_image(sectors: Vec<[u8; 512]>) -> Self {
        Self(Rc::new(Medium {
            sectors: RefCell::new(sectors),
            writes: Cell::new(0),
            cut: Cell::new(None),
        }))
    }

    fn open(&self) -> Repo<SegmentBackend<Self>> {
        Repo::open(self.clone()).unwrap()
    }
}

impl SectorIo for Disk {
    fn read(&self, lba: u64, dst: &mut [u8; 512]) -> Result<(), BackendError> {
        *dst = self.0.sectors.borrow()[lba as usize];
        Ok(())
    }

    fn write(&self, lba: u64, src: &[u8; 512]) -> Result<(), BackendError> {
        let n = self.0.writes.get() + 1;
        self.0.writes.set(n);
        let mut sectors = self.0.sectors.borrow_mut();
        if let Some((_, bytes)) = self.0.cut.get().filter(|(at, _)| *at == n) {
            sectors[lba as usize][..bytes].copy_from_slice(&src[..bytes]);
            return Err(BackendError::new("interrupted sector"));
        }
        sectors[lba as usize] = *src;
        Ok(())
    }

    fn sectors(&self) -> u64 {
        self.0.sectors.borrow().len() as u64
    }
}

std::thread_local! {
    static SIM_NOW: Cell<u64> = const { Cell::new(1_000_000) };
}

fn sim_clock() -> u64 {
    SIM_NOW.with(|c| c.get())
}

fn sim_reset_clock() {
    SIM_NOW.with(|c| c.set(1_000_000));
}

fn sim_advance(ticks: u64) {
    SIM_NOW.with(|c| c.set(c.get() + ticks));
}

/// 将字节流按信道自适应批大小切分（每帧不超过 `SIM_FRAME_MAX`），经真实 `SimulatedChannel` 完整传输并重组。
fn transfer_over_simulated_channel(
    ch: &mut SimulatedChannel,
    payload: &[u8],
    step_ticks: u64,
) -> (Vec<u8>, usize) {
    let observed_bps = ch.metrics().throughput_bps();
    let batch_limit = adaptive_batch_bytes(observed_bps);
    // 单帧载荷上限受信道 MTU 与自适应批上限共同约束。
    let frame_cap = batch_limit.min(SIM_FRAME_MAX);

    let mut received = Vec::with_capacity(payload.len());
    let mut rx_buf = [0u8; SIM_FRAME_MAX];

    for batch in payload.chunks(batch_limit.max(1)) {
        for frame in batch.chunks(frame_cap.max(1)) {
            loop {
                match ch.send(frame) {
                    Ok(()) => break,
                    Err(ChannelError::NotReady) => {
                        if let Ok(n) = ch.recv(&mut rx_buf) {
                            received.extend_from_slice(&rx_buf[..n]);
                        } else {
                            sim_advance(step_ticks);
                        }
                    }
                    Err(e) => panic!("simulated send failed: {e:?}"),
                }
            }
        }
        // 本批次完整到达接收端，更新信道吞吐指标后再调度下一批次。
        while received.len() < payload.len() {
            match ch.recv(&mut rx_buf) {
                Ok(n) => {
                    received.extend_from_slice(&rx_buf[..n]);
                }
                Err(ChannelError::NotReady) => {
                    if ch.metrics().rx_frames == ch.metrics().tx_frames {
                        break;
                    }
                    sim_advance(step_ticks);
                }
                Err(e) => panic!("simulated recv failed: {e:?}"),
            }
        }
    }

    assert_eq!(received, payload);
    (received, batch_limit)
}

#[test]
fn sync_markers_prefix_override_pkg_exclusion_and_segment_cold_replay() {
    let disk = Disk::blank(128);
    let mut repo = disk.open();

    // 默认均为 Sync
    assert_eq!(repo.effective_sync_class("/data/doc.txt"), SyncClass::Sync);
    assert!(!repo.is_sync_excluded("/data/doc.txt"));

    // 父目录 LocalOnly + 子文件显式覆盖回 Sync
    repo.set_sync_class("/data/cache/", SyncClass::LocalOnly)
        .unwrap();
    repo.set_sync_class("/data/cache/keep.txt", SyncClass::Sync)
        .unwrap();
    // 幂等重复写入不追加额外磁盘扇区
    let writes_before = disk.0.writes.get();
    repo.set_sync_class("/data/cache", SyncClass::LocalOnly)
        .unwrap();
    assert_eq!(disk.0.writes.get(), writes_before);

    assert_eq!(
        repo.effective_sync_class("/data/cache"),
        SyncClass::LocalOnly
    );
    assert_eq!(
        repo.effective_sync_class("/data/cache/draft.tmp"),
        SyncClass::LocalOnly
    );
    assert_eq!(
        repo.effective_sync_class("/data/cache/sub/blob"),
        SyncClass::LocalOnly
    );
    assert_eq!(
        repo.effective_sync_class("/data/cache/keep.txt"),
        SyncClass::Sync
    );
    // 不可按字符串前缀误匹配同级目录 `/data/cache2`
    assert_eq!(repo.effective_sync_class("/data/cache2/a"), SyncClass::Sync);

    // 私有包底层 `/pkg/*` 与 `/pkg/@src/...` 即使显式标记 Sync 也恒定排除
    repo.set_sync_class("/pkg/vault/secret", SyncClass::Sync)
        .unwrap();
    assert!(repo.is_sync_excluded("/pkg"));
    assert!(repo.is_sync_excluded("/pkg/vault/secret"));
    assert!(repo.is_sync_excluded("/pkg/@src/community/vault/secret"));
    assert!(!repo.is_sync_excluded("/pkgconfig/app.conf"));

    // 非法路径拒绝
    assert!(matches!(
        repo.set_sync_class("relative/path", SyncClass::LocalOnly),
        Err(Error::InvalidArg(_))
    ));
    assert!(matches!(
        repo.set_sync_class("/data/../escape", SyncClass::LocalOnly),
        Err(Error::InvalidArg(_))
    ));

    // 模拟冷重启回放
    drop(repo);
    let reopened = disk.open();
    assert_eq!(
        reopened.effective_sync_class("/data/cache/draft.tmp"),
        SyncClass::LocalOnly
    );
    assert_eq!(
        reopened.effective_sync_class("/data/cache/keep.txt"),
        SyncClass::Sync
    );
    assert_eq!(
        reopened.list_sync_markers(),
        &[
            (String::from("/data/cache"), SyncClass::LocalOnly),
            (String::from("/data/cache/keep.txt"), SyncClass::Sync),
            (String::from("/pkg/vault/secret"), SyncClass::Sync),
        ]
    );
    drop(reopened);

    // 写入中断时已发布的标记表保持原子一致，且重试可成功落盘
    let baseline = disk.0.sectors.borrow().clone();
    let cut = Disk::from_image(baseline);
    let mut r = cut.open();
    cut.0.cut.set(Some((1, 32)));
    assert!(r.set_sync_class("/data/scratch", SyncClass::LocalOnly).is_err());
    assert_eq!(r.effective_sync_class("/data/scratch"), SyncClass::Sync);
    drop(r);
    let mut recovered = cut.open();
    assert_eq!(
        recovered.effective_sync_class("/data/scratch"),
        SyncClass::Sync
    );
    recovered
        .set_sync_class("/data/scratch", SyncClass::LocalOnly)
        .unwrap();
    assert_eq!(
        cut.open().effective_sync_class("/data/scratch"),
        SyncClass::LocalOnly
    );
}

#[test]
fn archive_export_excludes_local_only_and_pkg_and_import_verifies_and_dedups() {
    let mut src = Repo::new(MemBackend::new());
    let mut ov = WorkspaceOverlay::empty(0);
    ov.mkdir("/data", 1).unwrap();
    ov.mkdir("/data/sync", 1).unwrap();
    ov.mkdir("/data/cache", 1).unwrap();
    ov.mkdir("/pkg", 1).unwrap();
    ov.mkdir("/pkg/vault", 1).unwrap();
    ov.mkdir("/pkg/@src", 1).unwrap();
    ov.mkdir("/pkg/@src/community", 1).unwrap();
    ov.mkdir("/pkg/@src/community/vault", 1).unwrap();
    ov.write("/data/sync/doc.txt", b"sync-v1", 10).unwrap();
    ov.write("/data/cache/draft.tmp", b"local-secret-draft", 11)
        .unwrap();
    ov.write("/data/cache/keep.txt", b"explicit-sync-child", 12)
        .unwrap();
    ov.write("/pkg/vault/key", b"official-pkg-private", 13)
        .unwrap();
    ov.write("/pkg/@src/community/vault/key", b"tp-pkg-private", 14)
        .unwrap();
    let _ = ov.commit(&mut src).unwrap();

    src.set_sync_class("/data/cache", SyncClass::LocalOnly)
        .unwrap();
    src.set_sync_class("/data/cache/keep.txt", SyncClass::Sync)
        .unwrap();

    let (arc_bytes, stats) = export_archive(&mut src, "main").unwrap();
    assert_eq!(&arc_bytes[..8], ARCHIVE_MAGIC);
    assert_eq!(stats.files_included, 2); // doc.txt + cache/keep.txt
    assert_eq!(stats.files_excluded, 3); // draft.tmp + /pkg/vault/key + /pkg/@src/...
    assert_eq!(stats.total_bytes, arc_bytes.len());
    assert!(stats.objects_exported > 0);
    // 敏感字节绝不出现在归档载荷中
    assert!(!arc_bytes
        .windows(b"local-secret-draft".len())
        .any(|w| w == b"local-secret-draft"));
    assert!(!arc_bytes
        .windows(b"official-pkg-private".len())
        .any(|w| w == b"official-pkg-private"));
    assert!(!arc_bytes
        .windows(b"tp-pkg-private".len())
        .any(|w| w == b"tp-pkg-private"));

    // 导入到全新目标仓库：全部对象新写入
    let mut dst = Repo::new(MemBackend::new());
    let first = import_archive(&mut dst, &arc_bytes, "restored").unwrap();
    assert_eq!(first.imported_new, stats.objects_exported);
    assert_eq!(first.skipped_existing, 0);
    assert_eq!(first.total_objects, stats.objects_exported);

    let restored_ov = WorkspaceOverlay::mount(0, &dst, dst.fs_root("restored").unwrap()).unwrap();
    assert_eq!(restored_ov.read(&dst, "/data/sync/doc.txt").unwrap(), b"sync-v1");
    assert_eq!(
        restored_ov.read(&dst, "/data/cache/keep.txt").unwrap(),
        b"explicit-sync-child"
    );
    assert!(matches!(
        restored_ov.read(&dst, "/data/cache/draft.tmp"),
        Err(FsError::NotFound { .. })
    ));
    assert!(matches!(
        restored_ov.read(&dst, "/pkg/vault/key"),
        Err(FsError::NotFound { .. })
    ));
    assert!(matches!(
        restored_ov.read(&dst, "/pkg/@src/community/vault/key"),
        Err(FsError::NotFound { .. })
    ));

    // 二次导入同一归档：100% CAS 去重（imported_new == 0, skipped_existing > 0）
    let second = import_archive(&mut dst, &arc_bytes, "restored-2").unwrap();
    assert_eq!(second.imported_new, 0);
    assert_eq!(second.skipped_existing, stats.objects_exported);

    // 禁止导入到 `trash/*`
    assert!(matches!(
        import_archive(&mut dst, &arc_bytes, "trash/illegal"),
        Err(Error::InvalidArg(_))
    ));

    // 任意单比特篡改（魔数、主体对象、尾部摘要）均拒绝且零污染
    let mut fresh = Repo::new(MemBackend::new());
    for flip_idx in [0usize, 10, arc_bytes.len() / 2, arc_bytes.len() - 1] {
        let mut tampered = arc_bytes.clone();
        tampered[flip_idx] ^= 0x01;
        assert!(import_archive(&mut fresh, &tampered, "bad").is_err());
        assert_eq!(fresh.object_count(), 0);
        assert!(fresh.fs_root("bad").is_err());
    }
}

#[test]
fn two_node_incremental_cas_sync_over_simulated_channel_and_adaptive_batching() {
    sim_reset_clock();

    let mut node_a = Repo::new(MemBackend::new());
    let mut ov_a = WorkspaceOverlay::empty(1);
    ov_a.mkdir("/data", 1).unwrap();
    ov_a.mkdir("/data/cache", 1).unwrap();
    // 一个较大的稳定文件（多次同步期间保持不变）+ 一个可变文档 + 一个 LocalOnly 文件
    let large_stable: Vec<u8> = (0..6000).map(|i| ((i * 31 + 7) & 0xff) as u8).collect();
    ov_a.write("/data/stable.bin", &large_stable, 10).unwrap();
    ov_a.write("/data/doc.txt", b"version-1", 11).unwrap();
    ov_a.write("/data/cache/local.tmp", b"never-sync-me", 12)
        .unwrap();
    let _ = ov_a.commit(&mut node_a).unwrap();
    node_a
        .set_sync_class("/data/cache", SyncClass::LocalOnly)
        .unwrap();

    let mut node_b = Repo::new(MemBackend::new());

    // 1. 低速 SimulatedChannel（~400 B/s ≈ 3.2 Kbps < 100 Kbps -> 2 KiB 批窗口）
    let mut low_buf = vec![0u8; SIM_QUEUE_CAP * SIM_FRAME_MAX];
    let mut low_ch = SimulatedChannel::new(low_buf.as_mut_ptr() as usize, sim_clock);
    low_ch.set_limits(400, TICKS_PER_SEC / 10);

    let (ad1, excluded1) = build_advertisement(&mut node_a, "main").unwrap();
    assert_eq!(excluded1, 1);
    let want1 = compute_want_list(&node_b, &ad1);
    assert_eq!(want1.len(), ad1.object_hashes.len());
    let delta1 = encode_delta(&node_a, &ad1, &want1).unwrap();
    assert_eq!(&delta1[..8], DELTA_MAGIC);

    let (wire_delta1, _) = transfer_over_simulated_channel(&mut low_ch, &delta1, 100_000);
    let low_bps = low_ch.metrics().throughput_bps();
    let low_batch = adaptive_batch_bytes(low_bps);
    assert!(low_bps > 0 && low_bps < 100_000, "low_bps={low_bps}");
    assert_eq!(low_batch, BATCH_LOW_BYTES);

    let apply1 = apply_delta(&mut node_b, &wire_delta1, "shadow/node-a", Some("main")).unwrap();
    let prog1 = SyncProgress {
        advertised_objects: ad1.object_hashes.len(),
        missing_objects: want1.len(),
        transferred_bytes: wire_delta1.len(),
        skipped_existing: apply1.skipped_existing,
        batch_limit_bytes: low_batch,
    };
    assert_eq!(prog1.missing_objects, prog1.advertised_objects);
    assert_eq!(apply1.imported_new, want1.len());
    assert!(apply1.conflicts.is_empty());

    // 验证只读 shadow/node-a 分支可读且禁止 checkout
    assert!(matches!(
        node_b.switch_branch("shadow/node-a"),
        Err(Error::InvalidArg(_))
    ));
    let b_ov = WorkspaceOverlay::mount(2, &node_b, node_b.fs_root("main").unwrap()).unwrap();
    assert_eq!(b_ov.read(&node_b, "/data/stable.bin").unwrap(), large_stable);
    assert_eq!(b_ov.read(&node_b, "/data/doc.txt").unwrap(), b"version-1");
    assert!(matches!(
        b_ov.read(&node_b, "/data/cache/local.tmp"),
        Err(FsError::NotFound { .. })
    ));

    // 2. 在 Node A 仅修改 doc.txt；重新同步时仅拉取缺失增量（stable.bin 块完全跳过！）
    ov_a.write("/data/doc.txt", b"version-2-incremental", 20)
        .unwrap();
    let _ = ov_a.commit(&mut node_a).unwrap();

    // 使用高速 SimulatedChannel（500 KB/s = 4 Mbps >= 1 Mbps -> 32 KiB 批窗口）对比自适应批大小
    sim_reset_clock();
    let mut high_buf = vec![0u8; SIM_QUEUE_CAP * SIM_FRAME_MAX];
    let mut high_ch = SimulatedChannel::new(high_buf.as_mut_ptr() as usize, sim_clock);
    high_ch.set_limits(500_000, TICKS_PER_SEC / 1000);
    // 预热高速信道并测量其真实吞吐指标
    let probe = vec![0x5Au8; 1024];
    let _ = transfer_over_simulated_channel(&mut high_ch, &probe, 1_000);
    let high_bps = high_ch.metrics().throughput_bps();
    let high_batch = adaptive_batch_bytes(high_bps);
    assert!(high_bps >= 1_000_000, "high_bps={high_bps}");
    assert_eq!(high_batch, BATCH_HIGH_BYTES);
    assert!(high_batch > low_batch);
    assert_eq!(adaptive_batch_bytes(500_000), BATCH_MID_BYTES);

    let (ad2, excluded2) = build_advertisement(&mut node_a, "main").unwrap();
    assert_eq!(excluded2, 1);
    let want2 = compute_want_list(&node_b, &ad2);
    // 严格只传输缺失对象，大文件 stable.bin 全部跳过
    assert!(
        want2.len() < ad2.object_hashes.len(),
        "want2={} advertised={}",
        want2.len(),
        ad2.object_hashes.len()
    );
    let delta2 = encode_delta(&node_a, &ad2, &want2).unwrap();
    assert!(
        delta2.len() < delta1.len() / 2,
        "incremental delta {}B should be much smaller than full {}B",
        delta2.len(),
        delta1.len()
    );

    let (wire_delta2, used_batch) = transfer_over_simulated_channel(&mut high_ch, &delta2, 1_000);
    assert_eq!(used_batch, BATCH_HIGH_BYTES);
    let apply2 = apply_delta(&mut node_b, &wire_delta2, "shadow/node-a", Some("main")).unwrap();
    assert_eq!(apply2.imported_new, want2.len());
    assert!(apply2.conflicts.is_empty());

    let b_ov2 = WorkspaceOverlay::mount(2, &node_b, node_b.fs_root("main").unwrap()).unwrap();
    assert_eq!(
        b_ov2.read(&node_b, "/data/doc.txt").unwrap(),
        b"version-2-incremental"
    );
    assert_eq!(b_ov2.read(&node_b, "/data/stable.bin").unwrap(), large_stable);

    // 同步后再做单机分支基线差集校验
    node_a.create_branch("base-ref").unwrap();
    ov_a.write("/data/doc.txt", b"version-3-branch", 30)
        .unwrap();
    let _ = ov_a.commit(&mut node_a).unwrap();
    let (ad3, _) = build_advertisement(&mut node_a, "main").unwrap();
    let want_vs_base = compute_want_list_against_branch(&node_a, &ad3, Some("base-ref")).unwrap();
    assert!(want_vs_base.len() < ad3.object_hashes.len());
}

#[test]
fn concurrent_lww_converges_deterministically_and_non_lww_surfaces_conflict() {
    // 共同基线
    let mut node_a = Repo::new(MemBackend::new());
    let mut ov_a = WorkspaceOverlay::empty(1);
    ov_a.mkdir("/data", 1).unwrap();
    ov_a.write("/data/state.lww", b"base-lww", 10).unwrap();
    ov_a.write("/data/tie.lww", b"base-tie", 10).unwrap();
    ov_a.write("/data/doc.txt", b"base-doc", 10).unwrap();
    let _ = ov_a.commit(&mut node_a).unwrap();

    // 同步基线至 Node B
    let mut node_b = Repo::new(MemBackend::new());
    let (ad0, _) = build_advertisement(&mut node_a, "main").unwrap();
    let d0 = encode_delta(&node_a, &ad0, &compute_want_list(&node_b, &ad0)).unwrap();
    apply_delta(&mut node_b, &d0, "shadow/node-a", Some("main")).unwrap();
    // Node A 也记录对 B 的初始远端跟踪指针
    let (adb0, _) = build_advertisement(&mut node_b, "main").unwrap();
    let db0 = encode_delta(&node_b, &adb0, &compute_want_list(&node_a, &adb0)).unwrap();
    apply_delta(&mut node_a, &db0, "shadow/node-b", None).unwrap();

    // 两侧并发修改：
    // - state.lww: B 时间戳更新 (200 > 100) -> 两侧必须收敛至 "from-b-newer"
    // - tie.lww:   两侧相同时间戳 (150 == 150) -> 按 BLAKE3 内容地址对称收敛至同一值
    // - doc.txt:   非 .lww 并发修改 -> 两侧均返回结构化 MergeConflict 且保留各自本地版本
    ov_a.write("/data/state.lww", b"from-a-older", 100).unwrap();
    ov_a.write("/data/tie.lww", b"tie-alpha", 150).unwrap();
    ov_a.write("/data/doc.txt", b"doc-from-a", 120).unwrap();
    ov_a.write("/data/only-a.txt", b"a-file", 121).unwrap();
    let _ = ov_a.commit(&mut node_a).unwrap();

    let mut ov_b = WorkspaceOverlay::mount(2, &node_b, node_b.fs_root("main").unwrap()).unwrap();
    ov_b.write("/data/state.lww", b"from-b-newer", 200).unwrap();
    ov_b.write("/data/tie.lww", b"tie-beta", 150).unwrap();
    ov_b.write("/data/doc.txt", b"doc-from-b", 180).unwrap();
    ov_b.write("/data/only-b.txt", b"b-file", 181).unwrap();
    let _ = ov_b.commit(&mut node_b).unwrap();

    // 分别在合并前生成双向增量包
    let (ada, _) = build_advertisement(&mut node_a, "main").unwrap();
    let (adb, _) = build_advertisement(&mut node_b, "main").unwrap();
    let delta_a_to_b = encode_delta(&node_a, &ada, &compute_want_list(&node_b, &ada)).unwrap();
    let delta_b_to_a = encode_delta(&node_b, &adb, &compute_want_list(&node_a, &adb)).unwrap();

    // Node B 应用来自 Node A 的增量；Node A 应用来自 Node B 的增量
    let res_b = apply_delta(&mut node_b, &delta_a_to_b, "shadow/node-a", Some("main")).unwrap();
    let res_a = apply_delta(&mut node_a, &delta_b_to_a, "shadow/node-b", Some("main")).unwrap();

    assert_eq!(res_b.conflicts.len(), 1);
    assert_eq!(res_b.conflicts[0].path, "/data/doc.txt");
    assert_eq!(res_a.conflicts.len(), 1);
    assert_eq!(res_a.conflicts[0].path, "/data/doc.txt");

    let final_a = WorkspaceOverlay::mount(1, &node_a, node_a.fs_root("main").unwrap()).unwrap();
    let final_b = WorkspaceOverlay::mount(2, &node_b, node_b.fs_root("main").unwrap()).unwrap();

    // `.lww` 双向严格收敛一致（含不同时间戳与相同时间戳平手裁决）
    assert_eq!(final_a.read(&node_a, "/data/state.lww").unwrap(), b"from-b-newer");
    assert_eq!(final_b.read(&node_b, "/data/state.lww").unwrap(), b"from-b-newer");
    assert_eq!(
        final_a.read(&node_a, "/data/tie.lww").unwrap(),
        final_b.read(&node_b, "/data/tie.lww").unwrap()
    );
    // 无冲突文件双方齐全
    assert_eq!(final_a.read(&node_a, "/data/only-b.txt").unwrap(), b"b-file");
    assert_eq!(final_b.read(&node_b, "/data/only-a.txt").unwrap(), b"a-file");
    // 冲突的非 `.lww` 文件各自保留本侧修改
    assert_eq!(final_a.read(&node_a, "/data/doc.txt").unwrap(), b"doc-from-a");
    assert_eq!(final_b.read(&node_b, "/data/doc.txt").unwrap(), b"doc-from-b");
}

#[test]
fn tampered_or_incomplete_delta_fails_without_polluting_cas_or_branch() {
    let mut node_a = Repo::new(MemBackend::new());
    let mut ov_a = WorkspaceOverlay::empty(1);
    ov_a.mkdir("/data", 1).unwrap();
    ov_a.write("/data/a.txt", b"alpha-payload", 10).unwrap();
    ov_a.write("/data/b.txt", b"beta-payload", 11).unwrap();
    let _ = ov_a.commit(&mut node_a).unwrap();

    let (ad, _) = build_advertisement(&mut node_a, "main").unwrap();
    let full_delta = encode_delta(&node_a, &ad, &ad.object_hashes).unwrap();

    // 1. 篡改对象字节并重算外层摘要 -> 必须被逐对象 BLAKE3 校验拦截且零污染！
    let mut node_b = Repo::new(MemBackend::new());
    let mut forged = full_delta.clone();
    // 定位到载荷中的 "alpha-payload" 字节并翻转 1 bit
    let pos = forged
        .windows(b"alpha-payload".len())
        .position(|w| w == b"alpha-payload")
        .unwrap();
    forged[pos] ^= 0x01;
    // 故意重算外层信封摘要，专门验证内嵌对象级 BLAKE3 校验生效
    let body_len = forged.len() - 32;
    let mut h = blake3::Hasher::new();
    h.update(b"sos-delta-v1\0");
    h.update(&forged[..body_len]);
    forged[body_len..].copy_from_slice(h.finalize().as_bytes());

    let err = apply_delta(&mut node_b, &forged, "shadow/node-a", None).unwrap_err();
    assert!(matches!(err, Error::HashMismatch { .. }), "got {err:?}");
    assert_eq!(node_b.object_count(), 0);
    assert!(node_b.fs_root("shadow/node-a").is_err());

    // 2. 外层信封单比特篡改 -> HashMismatch 且零污染
    let mut bad_env = full_delta.clone();
    *bad_env.last_mut().unwrap() ^= 0x80;
    assert!(matches!(
        apply_delta(&mut node_b, &bad_env, "shadow/node-a", None),
        Err(Error::HashMismatch { .. })
    ));
    assert_eq!(node_b.object_count(), 0);
    assert!(node_b.fs_root("shadow/node-a").is_err());

    // 3. 缺失部分必需对象的残缺增量包 -> ObjectNotFound 且零污染（不残留孤立对象！）
    let partial_want = &ad.object_hashes[..ad.object_hashes.len() - 1];
    let incomplete_delta = encode_delta(&node_a, &ad, partial_want).unwrap();
    let err = apply_delta(&mut node_b, &incomplete_delta, "shadow/node-a", None).unwrap_err();
    assert!(matches!(err, Error::ObjectNotFound { .. }), "got {err:?}");
    assert_eq!(node_b.object_count(), 0);
    assert!(node_b.fs_root("shadow/node-a").is_err());
}
