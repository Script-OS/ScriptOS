//! Comprehensive tests for Foundation 2:
//! - Reachable root-set Mark-and-Sweep CAS GC (`gc.rs`, `Repo::gc_and_compact`, `Repo::volume_usage`)
//! - Crash-safe dual-arena dual-root segment compaction (`segment.rs`)
//! - Exhaustive mid-compaction & post-root-flip power-loss fault injection
//! - Infinite multi-cycle longevity on tiny 512-sector disk (automatic compaction)
//! - Online & offline dynamic volume expansion (`sync_volume_capacity`, straddle safety, rebalancing)
//! - Legacy `LOREseg1` v1 root backwards-compatibility & upgrade
//! - Edge cases: full-arena branch delete, `GcMode::ReachableWithHistory`, genuine `NoSpace`, archive/delta auto-compact

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use lore_store::segment::{SectorIo, SegmentBackend};
use lore_store::{
    apply_delta, build_advertisement, encode_delta, export_archive, import_archive,
    init_branch_from_template, BackendError, Error, FsError, GcMode, Hash, InitMode, MemBackend,
    PersistedPolicy, PersistedTemplate, Repo, StoreBackend, SyncClass, WorkspaceOverlay,
};

#[derive(Clone)]
struct FaultInjectDisk(Rc<Medium>);

struct Medium {
    sectors: RefCell<Vec<[u8; 512]>>,
    writes: Cell<usize>,
    /// Optional fault trigger: `(write_index_1_based, bytes_written_before_error)`.
    cut: Cell<Option<(usize, usize)>>,
    /// Recorded LBAs written since last `clear_write_log()`.
    write_log: RefCell<Vec<u64>>,
}

impl FaultInjectDisk {
    fn blank(n: usize) -> Self {
        Self::from_image(vec![[0u8; 512]; n])
    }

    fn from_image(sectors: Vec<[u8; 512]>) -> Self {
        Self(Rc::new(Medium {
            sectors: RefCell::new(sectors),
            writes: Cell::new(0),
            cut: Cell::new(None),
            write_log: RefCell::new(Vec::new()),
        }))
    }

    fn snapshot_image(&self) -> Vec<[u8; 512]> {
        self.0.sectors.borrow().clone()
    }

    fn open(&self) -> Repo<SegmentBackend<Self>> {
        Repo::open(self.clone()).unwrap()
    }

    fn reset_counters(&self) {
        self.0.writes.set(0);
        self.0.cut.set(None);
        self.0.write_log.borrow_mut().clear();
    }

    fn write_count(&self) -> usize {
        self.0.writes.get()
    }

    fn write_log(&self) -> Vec<u64> {
        self.0.write_log.borrow().clone()
    }

    fn fail_on_write(&self, write_num: usize, partial_bytes: usize) {
        self.0.cut.set(Some((write_num, partial_bytes)));
    }

    fn clear_fault(&self) {
        self.0.cut.set(None);
    }

    /// Dynamically grow the backing disk image in-place (online or offline).
    fn grow_to(&self, new_sector_count: usize) {
        let mut sectors = self.0.sectors.borrow_mut();
        assert!(
            new_sector_count >= sectors.len(),
            "grow_to must not shrink ({new_sector_count} < {})",
            sectors.len()
        );
        sectors.resize(new_sector_count, [0u8; 512]);
    }
}

impl SectorIo for FaultInjectDisk {
    fn read(&self, lba: u64, dst: &mut [u8; 512]) -> Result<(), BackendError> {
        let sectors = self.0.sectors.borrow();
        let idx = lba as usize;
        if idx >= sectors.len() {
            return Err(BackendError::new("read out of range"));
        }
        *dst = sectors[idx];
        Ok(())
    }

    fn write(&self, lba: u64, src: &[u8; 512]) -> Result<(), BackendError> {
        let n = self.0.writes.get() + 1;
        self.0.writes.set(n);
        let mut sectors = self.0.sectors.borrow_mut();
        let idx = lba as usize;
        if idx >= sectors.len() {
            return Err(BackendError::new("write out of range"));
        }
        if let Some((_, bytes)) = self.0.cut.get().filter(|(at, _)| *at == n) {
            if bytes > 0 {
                sectors[idx][..bytes].copy_from_slice(&src[..bytes]);
                self.0.write_log.borrow_mut().push(lba);
            }
            return Err(BackendError::new("injected power-loss sector error"));
        }
        sectors[idx] = *src;
        self.0.write_log.borrow_mut().push(lba);
        Ok(())
    }

    fn sectors(&self) -> u64 {
        self.0.sectors.borrow().len() as u64
    }
}

fn pseudo_random(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1) | 1;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(&state.to_le_bytes());
    }
    out.truncate(len);
    out
}

fn sample_policy(version: u32) -> PersistedPolicy {
    PersistedPolicy {
        max_safe_ttl_ms: 10_000 * version,
        user_caps: 0x00FF + version,
        ws_quota_blocks: 64 * version,
        allow_experimental: version % 2 == 1,
        templates: vec![
            PersistedTemplate {
                name: String::from("ro-base"),
                caps: 0x0003,
                ttl_ms: 1_000,
            },
            PersistedTemplate {
                name: format!("tpl-{version}"),
                caps: 0x001F,
                ttl_ms: 5_000 * version,
            },
        ],
    }
}

/// Populate a repository with rich live + dead state (multi-version overwrites,
/// active user branch, `trash/*`, purged & deleted branches, `shadow/*`, packages,
/// sync markers, policy, and orphaned detached blobs).
struct RichFixture {
    doc_v4: Vec<u8>,
    shared_payload: Vec<u8>,
    ws_live_payload: Vec<u8>,
    trashed_payload: Vec<u8>,
    shadow_payload: Vec<u8>,
    old_doc_v1_obj: Hash,
    orphan_obj: Hash,
    pkg_revs: Vec<Hash>,
    latest_policy: PersistedPolicy,
}

fn populate_rich_repo<B: StoreBackend>(repo: &mut Repo<B>) -> RichFixture {
    let shared_payload = pseudo_random(24 * 1024, 0x1111_2222);
    let doc_v1 = pseudo_random(6 * 1024, 0xAAAA_0001);
    let doc_v2 = pseudo_random(6 * 1024, 0xAAAA_0002);
    let doc_v3 = pseudo_random(6 * 1024, 0xAAAA_0003);
    let doc_v4 = pseudo_random(4 * 1024, 0xAAAA_0004);
    let obsolete = pseudo_random(8 * 1024, 0xDEAD_0001);

    let mut ov = WorkspaceOverlay::empty(0);
    ov.mkdir("/data", 1).unwrap();
    ov.mkdir("/data/cache", 1).unwrap();
    ov.write("/data/shared.bin", &shared_payload, 10).unwrap();
    ov.write("/data/doc.txt", &doc_v1, 11).unwrap();
    ov.write("/data/obsolete.bin", &obsolete, 12).unwrap();
    let root1 = ov.commit(repo).unwrap();
    let old_doc_v1_obj = {
        let m = WorkspaceOverlay::mount(0, repo, root1).unwrap();
        m.stat_ino_hash("/data/doc.txt").unwrap().1
    };

    // Create a branch that will be trashed (must remain LIVE)
    init_branch_from_template(repo, "main", "ws-trashed", InitMode::FullCopy, None).unwrap();
    repo.switch_branch("ws-trashed").unwrap();
    let trashed_payload = pseudo_random(3 * 1024, 0x7777_0001);
    let mut t_ov = WorkspaceOverlay::mount(1, repo, repo.fs_root("ws-trashed").unwrap()).unwrap();
    t_ov.write("/data/trash-only.bin", &trashed_payload, 20).unwrap();
    t_ov.rm("/data/doc.txt", 21).unwrap();
    t_ov.rm("/data/obsolete.bin", 22).unwrap();
    t_ov.commit(repo).unwrap();
    repo.switch_branch("main").unwrap();
    assert_eq!(repo.trash_branch("ws-trashed").unwrap(), "trash/ws-trashed");

    // Create a branch that will be trashed AND purged (must be RECLAIMED)
    init_branch_from_template(repo, "main", "ws-purged", InitMode::FullCopy, None).unwrap();
    repo.switch_branch("ws-purged").unwrap();
    let purged_payload = pseudo_random(12 * 1024, 0x9999_0001);
    let mut p_ov = WorkspaceOverlay::mount(2, repo, repo.fs_root("ws-purged").unwrap()).unwrap();
    p_ov.write("/data/purged-only.bin", &purged_payload, 30).unwrap();
    p_ov.commit(repo).unwrap();
    repo.switch_branch("main").unwrap();
    repo.trash_branch("ws-purged").unwrap();
    repo.purge_trash("ws-purged").unwrap();

    // Create a branch that will be permanently deleted (must be RECLAIMED)
    init_branch_from_template(repo, "main", "ws-deleted", InitMode::FullCopy, None).unwrap();
    repo.switch_branch("ws-deleted").unwrap();
    let deleted_payload = pseudo_random(10 * 1024, 0x8888_0001);
    let mut d_ov = WorkspaceOverlay::mount(3, repo, repo.fs_root("ws-deleted").unwrap()).unwrap();
    d_ov.write("/data/deleted-only.bin", &deleted_payload, 35).unwrap();
    d_ov.commit(repo).unwrap();
    repo.switch_branch("main").unwrap();
    repo.delete_branch("ws-deleted").unwrap();

    // Create an active user branch with its own file (must remain LIVE)
    init_branch_from_template(repo, "main", "ws-live", InitMode::SharedBase, None).unwrap();
    repo.switch_branch("ws-live").unwrap();
    let ws_live_payload = pseudo_random(5 * 1024, 0x5555_0001);
    let mut l_ov = WorkspaceOverlay::mount(4, repo, repo.fs_root("ws-live").unwrap()).unwrap();
    l_ov.write("/data/live-branch.bin", &ws_live_payload, 40).unwrap();
    l_ov.rm("/data/doc.txt", 41).unwrap();
    l_ov.rm("/data/obsolete.bin", 42).unwrap();
    l_ov.commit(repo).unwrap();
    repo.switch_branch("main").unwrap();

    // Overwrite /data/doc.txt several times on main and delete obsolete.bin
    ov.write("/data/doc.txt", &doc_v2, 50).unwrap();
    ov.commit(repo).unwrap();
    ov.write("/data/doc.txt", &doc_v3, 51).unwrap();
    ov.commit(repo).unwrap();
    ov.write("/data/doc.txt", &doc_v4, 52).unwrap();
    ov.rm("/data/obsolete.bin", 53).unwrap();
    ov.commit(repo).unwrap();

    // Import a remote shadow/* branch via incremental delta (must remain LIVE)
    let mut peer = Repo::new(MemBackend::new());
    let mut peer_ov = WorkspaceOverlay::empty(9);
    peer_ov.mkdir("/remote", 1).unwrap();
    let shadow_payload = pseudo_random(3 * 1024, 0x4444_0001);
    peer_ov.write("/remote/sync.bin", &shadow_payload, 60).unwrap();
    peer_ov.commit(&mut peer).unwrap();
    let (ad, _) = build_advertisement(&mut peer, "main").unwrap();
    let delta = encode_delta(&peer, &ad, &ad.object_hashes).unwrap();
    apply_delta(repo, &delta, "shadow/peer1", None).unwrap();

    // Write an orphaned detached blob (must be RECLAIMED on explicit gc_and_compact)
    let orphan_obj = repo.put_detached(&pseudo_random(4 * 1024, 0xBADC_0FFE)).unwrap();

    // Sync markers (updated multiple times so log accumulates redundant records)
    repo.set_sync_class("/data/cache", SyncClass::Sync).unwrap();
    repo.set_sync_class("/data/cache", SyncClass::LocalOnly).unwrap();
    repo.set_sync_class("/data/cache/keep.txt", SyncClass::Sync)
        .unwrap();

    // Policy (multiple versions; only latest must survive)
    repo.save_policy(&sample_policy(1)).unwrap();
    repo.save_policy(&sample_policy(2)).unwrap();
    let latest_policy = sample_policy(3);
    repo.save_policy(&latest_policy).unwrap();

    // Leave active branch on ws-live to also verify non-default current_branch preservation!
    repo.switch_branch("ws-live").unwrap();

    let pkg_revs = vec![Hash::from([0x11; 32]), Hash::from([0x22; 32])];

    RichFixture {
        doc_v4,
        shared_payload,
        ws_live_payload,
        trashed_payload,
        shadow_payload,
        old_doc_v1_obj,
        orphan_obj,
        pkg_revs,
        latest_policy,
    }
}

fn verify_rich_state<B: StoreBackend>(repo: &Repo<B>, fx: &RichFixture) {
    assert_eq!(repo.current_branch(), "ws-live");
    assert_eq!(
        repo.list_branches(),
        vec![
            String::from("main"),
            String::from("shadow/peer1"),
            String::from("trash/ws-trashed"),
            String::from("ws-live"),
        ]
    );
    assert!(repo.branch_tip("ws-purged").is_err());
    assert!(repo.branch_tip("trash/ws-purged").is_err());
    assert!(repo.branch_tip("ws-deleted").is_err());

    let main_ov = WorkspaceOverlay::mount(0, repo, repo.fs_root("main").unwrap()).unwrap();
    assert_eq!(main_ov.read(repo, "/data/doc.txt").unwrap(), fx.doc_v4);
    assert_eq!(
        main_ov.read(repo, "/data/shared.bin").unwrap(),
        fx.shared_payload
    );
    assert!(matches!(
        main_ov.read(repo, "/data/obsolete.bin"),
        Err(FsError::NotFound { .. })
    ));

    let live_ov = WorkspaceOverlay::mount(1, repo, repo.fs_root("ws-live").unwrap()).unwrap();
    assert_eq!(
        live_ov.read(repo, "/data/live-branch.bin").unwrap(),
        fx.ws_live_payload
    );
    assert_eq!(
        live_ov.read(repo, "/data/shared.bin").unwrap(),
        fx.shared_payload
    );

    let trash_ov =
        WorkspaceOverlay::mount(2, repo, repo.fs_root("trash/ws-trashed").unwrap()).unwrap();
    assert_eq!(
        trash_ov.read(repo, "/data/trash-only.bin").unwrap(),
        fx.trashed_payload
    );
    assert_eq!(
        trash_ov.read(repo, "/data/shared.bin").unwrap(),
        fx.shared_payload
    );

    let shadow_ov =
        WorkspaceOverlay::mount(3, repo, repo.fs_root("shadow/peer1").unwrap()).unwrap();
    assert_eq!(
        shadow_ov.read(repo, "/remote/sync.bin").unwrap(),
        fx.shadow_payload
    );

    assert_eq!(
        repo.effective_sync_class("/data/cache/tmp"),
        SyncClass::LocalOnly
    );
    assert_eq!(
        repo.effective_sync_class("/data/cache/keep.txt"),
        SyncClass::Sync
    );
    assert_eq!(
        repo.list_sync_markers(),
        &[
            (String::from("/data/cache"), SyncClass::LocalOnly),
            (String::from("/data/cache/keep.txt"), SyncClass::Sync),
        ]
    );
    assert_eq!(repo.policy(), Some(&fx.latest_policy));
}

#[test]
fn mark_and_sweep_accuracy_preserves_all_live_state_and_reclaims_dead_blobs() {
    // --- 1. MemBackend ---
    let mut mem_repo = Repo::new(MemBackend::new());
    let fx_mem = populate_rich_repo(&mut mem_repo);
    let usage_before_mem = mem_repo.volume_usage();
    assert!(
        usage_before_mem.live_objects < usage_before_mem.total_objects,
        "expected garbage objects before GC: {usage_before_mem:?}"
    );
    assert!(mem_repo.backend().has(&fx_mem.old_doc_v1_obj).unwrap());
    assert!(mem_repo.backend().has(&fx_mem.orphan_obj).unwrap());

    let stats_mem = mem_repo.gc_and_compact().unwrap();
    assert!(stats_mem.compacted);
    assert!(stats_mem.reclaimed_objects > 0);
    assert!(stats_mem.reclaimed_bytes > 20 * 1024);
    assert_eq!(stats_mem.live_objects, usage_before_mem.live_objects);
    assert_eq!(
        stats_mem.live_objects + stats_mem.reclaimed_objects,
        usage_before_mem.total_objects
    );
    assert!(!mem_repo.backend().has(&fx_mem.old_doc_v1_obj).unwrap());
    assert!(!mem_repo.backend().has(&fx_mem.orphan_obj).unwrap());
    verify_rich_state(&mem_repo, &fx_mem);

    // --- 2. SegmentBackend (dual-arena disk) ---
    let disk = FaultInjectDisk::blank(1024);
    let mut seg_repo = disk.open();
    let fx = populate_rich_repo(&mut seg_repo);
    seg_repo.save_package_revisions(&fx.pkg_revs).unwrap();

    let usage_before = seg_repo.volume_usage();
    assert_eq!(usage_before.total_sectors, 1024);
    assert_eq!(usage_before.arena_sectors, 511);
    assert_eq!(usage_before.active_arena, 0);
    assert!(usage_before.live_objects < usage_before.total_objects);

    let stats = seg_repo.gc_and_compact().unwrap();
    assert!(stats.compacted);
    assert!(stats.reclaimed_objects > 0);
    assert!(stats.reclaimed_bytes > 20 * 1024);
    assert!(
        stats.sectors_after < stats.sectors_before,
        "sectors must shrink after compaction: before={}, after={}",
        stats.sectors_before,
        stats.sectors_after
    );

    let usage_after = seg_repo.volume_usage();
    assert_eq!(usage_after.active_arena, 1);
    assert_eq!(usage_after.generation, usage_before.generation + 1);
    assert_eq!(usage_after.used_sectors, stats.sectors_after);
    assert_eq!(usage_after.live_objects, usage_after.total_objects);
    assert_eq!(usage_after.live_objects, stats.live_objects);
    assert!(!seg_repo.backend().has(&fx.old_doc_v1_obj).unwrap());
    assert!(!seg_repo.backend().has(&fx.orphan_obj).unwrap());
    verify_rich_state(&seg_repo, &fx);
    assert_eq!(
        seg_repo.backend().package_revisions(),
        Some(fx.pkg_revs.as_slice())
    );
    drop(seg_repo);

    // Cold reopen must recover 100% identical state from Arena 1
    let mut reopened = disk.open();
    assert_eq!(reopened.volume_usage().active_arena, 1);
    assert_eq!(reopened.volume_usage().used_sectors, stats.sectors_after);
    assert_eq!(
        reopened.backend().package_revisions(),
        Some(fx.pkg_revs.as_slice())
    );
    verify_rich_state(&reopened, &fx);

    // Explicitly empty package revisions `Some(&[])` MUST also survive compaction distinctly from `None`!
    reopened.save_package_revisions(&[]).unwrap();
    let stats2 = reopened.gc_and_compact().unwrap();
    assert!(stats2.compacted);
    assert_eq!(reopened.volume_usage().active_arena, 0);
    drop(reopened);

    let reopened2 = disk.open();
    assert_eq!(reopened2.volume_usage().active_arena, 0);
    assert_eq!(reopened2.backend().package_revisions(), Some(&[][..]));
    verify_rich_state(&reopened2, &fx);
}

#[test]
fn mid_compaction_power_loss_fault_injection_recovers_100_percent_pre_compaction() {
    let disk = FaultInjectDisk::blank(1024);
    let mut repo = disk.open();
    let fx = populate_rich_repo(&mut repo);
    repo.save_package_revisions(&fx.pkg_revs).unwrap();

    let pre_hdr = repo.backend().root_header();
    assert_eq!(pre_hdr.arena_id, 0);
    let pre_usage = repo.volume_usage();
    drop(repo);

    let baseline_image = disk.snapshot_image();

    // Probe a clean compaction to measure exact sector write count `total_writes`
    // and verify ZERO writes ever touch the old active arena `[pre_hdr.arena_start, pre_hdr.next_sector)`.
    let probe = FaultInjectDisk::from_image(baseline_image.clone());
    let mut probe_repo = probe.open();
    probe.reset_counters();
    let clean_stats = probe_repo.gc_and_compact().unwrap();
    let total_writes = probe.write_count();
    assert!(
        total_writes >= 10,
        "expected multi-sector compaction, got {total_writes} writes"
    );
    for lba in probe.write_log() {
        assert!(
            !(pre_hdr.arena_start..pre_hdr.next_sector).contains(&lba),
            "compaction illegally wrote into active arena sector {lba} (active: {}..{})",
            pre_hdr.arena_start,
            pre_hdr.next_sector
        );
    }
    drop(probe_repo);

    // Exhaustively inject power-loss failures at EVERY SINGLE WRITE `1..=total_writes`
    // (1st record sector, intermediate sectors, halfway, last record sector, and final root commit)
    // testing BOTH clean 0-byte refusal AND 120-byte torn sector corruption!
    for partial_bytes in [0usize, 120usize] {
        for cut_at in 1..=total_writes {
            let cut_disk = FaultInjectDisk::from_image(baseline_image.clone());
            let mut r = cut_disk.open();
            cut_disk.reset_counters();
            cut_disk.fail_on_write(cut_at, partial_bytes);

            let err = r.gc_and_compact().unwrap_err();
            assert!(
                matches!(err, Error::Backend(_)),
                "cut_at={cut_at}, partial={partial_bytes}: expected Backend error, got {err:?}"
            );
            // In-memory state must remain untouched on failed compaction
            assert_eq!(r.backend().root_header(), pre_hdr);
            drop(r);

            // Cold reopen must recover 100% of pre-compaction state with ZERO corruption!
            cut_disk.clear_fault();
            let mut recovered = cut_disk.open();
            assert_eq!(
                recovered.backend().root_header(),
                pre_hdr,
                "cut_at={cut_at}, partial={partial_bytes}: pre-compaction root must survive intact"
            );
            assert_eq!(recovered.volume_usage().active_arena, 0);
            assert_eq!(
                recovered.volume_usage().total_objects,
                pre_usage.total_objects
            );
            assert_eq!(
                recovered.backend().package_revisions(),
                Some(fx.pkg_revs.as_slice())
            );
            verify_rich_state(&recovered, &fx);
            // Even pre-compaction orphaned objects still exist untouched before retry
            assert!(recovered.backend().has(&fx.old_doc_v1_obj).unwrap());

            // Retrying compaction cleanly after recovery must succeed!
            let retry_stats = recovered.gc_and_compact().unwrap();
            assert_eq!(retry_stats, clean_stats);
            drop(recovered);

            let post_retry = cut_disk.open();
            assert_eq!(post_retry.volume_usage().active_arena, 1);
            assert_eq!(
                post_retry.backend().package_revisions(),
                Some(fx.pkg_revs.as_slice())
            );
            verify_rich_state(&post_retry, &fx);
        }
    }
}

#[test]
fn post_root_flip_crash_safety_and_arena_1_to_0_fault_injection() {
    let disk = FaultInjectDisk::blank(1024);
    let mut repo = disk.open();
    let fx = populate_rich_repo(&mut repo);
    repo.save_package_revisions(&fx.pkg_revs).unwrap();
    let gen0 = repo.volume_usage().generation;
    drop(repo);

    let baseline = disk.snapshot_image();

    // Measure write count for Arena 0 -> Arena 1 compaction
    let probe = FaultInjectDisk::from_image(baseline.clone());
    let mut pr = probe.open();
    probe.reset_counters();
    let stats_0_to_1 = pr.gc_and_compact().unwrap();
    let n_writes = probe.write_count();
    drop(pr);

    // 1. Simulate device reporting I/O error AFTER all 512 bytes of the new Root sector hit disk!
    //    Read-back verification must recognize the committed root and switch cleanly to Arena 1.
    let flipped_disk = FaultInjectDisk::from_image(baseline);
    let mut r = flipped_disk.open();
    flipped_disk.reset_counters();
    flipped_disk.fail_on_write(n_writes, 512);
    let stats = r.gc_and_compact().unwrap();
    assert_eq!(stats, stats_0_to_1);
    assert_eq!(r.volume_usage().active_arena, 1);
    assert_eq!(r.volume_usage().generation, gen0 + 1);
    drop(r);

    // Immediate reopen after root flip must land on Arena 1 with compacted sector usage
    flipped_disk.clear_fault();
    let arena1_repo = flipped_disk.open();
    let arena1_hdr = arena1_repo.backend().root_header();
    assert_eq!(arena1_hdr.arena_id, 1);
    assert_eq!(arena1_hdr.generation, gen0 + 1);
    assert_eq!(arena1_repo.volume_usage().used_sectors, stats.sectors_after);
    assert_eq!(
        arena1_repo.backend().package_revisions(),
        Some(fx.pkg_revs.as_slice())
    );
    verify_rich_state(&arena1_repo, &fx);
    drop(arena1_repo);

    // 2. Immediately compact Arena 1 -> Arena 0 (with ZERO intervening appends!)
    //    Inject power-loss cuts at EVERY write while Arena 0 is being overwritten:
    //    higher generation on Arena 1 MUST protect 100% of data against stale Arena 0 root!
    let arena1_image = flipped_disk.snapshot_image();
    let probe2 = FaultInjectDisk::from_image(arena1_image.clone());
    let mut pr2 = probe2.open();
    probe2.reset_counters();
    let stats_1_to_0 = pr2.gc_and_compact().unwrap();
    let n_writes_2 = probe2.write_count();
    let arena0_hdr = pr2.backend().root_header();
    assert_eq!(arena0_hdr.arena_id, 0);
    assert_eq!(arena0_hdr.generation, gen0 + 2);
    assert!(
        arena0_hdr.next_sector < arena1_hdr.next_sector,
        "Arena 0 next_sector ({}) is smaller than Arena 1 next_sector ({}), generation must govern selection",
        arena0_hdr.next_sector,
        arena1_hdr.next_sector
    );
    drop(pr2);

    for cut_at in 1..=n_writes_2 {
        let cut = FaultInjectDisk::from_image(arena1_image.clone());
        let mut r2 = cut.open();
        cut.reset_counters();
        cut.fail_on_write(cut_at, 120);
        assert!(r2.gc_and_compact().is_err(), "cut_at={cut_at}");
        drop(r2);

        cut.clear_fault();
        let rec = cut.open();
        assert_eq!(
            rec.backend().root_header(),
            arena1_hdr,
            "Arena 1 root must remain active when Arena 1 -> 0 fails at write {cut_at}"
        );
        verify_rich_state(&rec, &fx);
    }

    // Final clean Arena 1 -> Arena 0 compaction & cold reopen
    let mut final_repo = flipped_disk.open();
    assert_eq!(final_repo.gc_and_compact().unwrap(), stats_1_to_0);
    drop(final_repo);
    let reopened_arena0 = flipped_disk.open();
    assert_eq!(reopened_arena0.volume_usage().active_arena, 0);
    assert_eq!(reopened_arena0.volume_usage().generation, gen0 + 2);
    verify_rich_state(&reopened_arena0, &fx);
}

#[test]
fn infinite_multi_cycle_longevity_on_tiny_512_sector_disk() {
    // 512 sectors = 256 KiB total; each ping-pong arena = 255 sectors = 127.5 KiB!
    let disk = FaultInjectDisk::blank(512);
    let mut repo = disk.open();
    assert_eq!(repo.volume_usage().total_sectors, 512);
    assert_eq!(repo.volume_usage().arena_sectors, 255);

    let mut ov = WorkspaceOverlay::empty(0);
    ov.mkdir("/data", 1).unwrap();
    ov.mkdir("/data/cache", 1).unwrap();
    ov.commit(&mut repo).unwrap();

    let mut arena_flips = 0usize;
    let mut last_arena = repo.volume_usage().active_arena;
    let mut total_payload_written = 0usize;
    let mut last_primary = Vec::new();
    let mut last_secondary = Vec::new();
    let mut last_pkg = Vec::new();
    let mut last_policy = sample_policy(1);

    // 12 consecutive overwrite + commit + metadata cycles writing ~60 KiB per cycle
    // (~720 KiB total payload > 2.8x entire disk, > 5.6x single arena) with ZERO manual GC!
    for cycle in 1u32..=12 {
        let primary = pseudo_random(38 * 1024, 0xC000_0000 + u64::from(cycle) * 2);
        let secondary = pseudo_random(18 * 1024, 0xC000_0000 + u64::from(cycle) * 2 + 1);
        total_payload_written += primary.len() + secondary.len();

        ov.write("/data/primary.bin", &primary, u64::from(cycle) * 10)
            .unwrap();
        ov.write("/data/secondary.bin", &secondary, u64::from(cycle) * 10 + 1)
            .unwrap();
        ov.commit(&mut repo).unwrap();

        // Also churn branches, sync markers, packages, and policy on every cycle
        let tmp_branch = format!("tmp-{cycle}");
        init_branch_from_template(&mut repo, "main", &tmp_branch, InitMode::SharedBase, None)
            .unwrap();
        repo.delete_branch(&tmp_branch).unwrap();

        let class = if cycle % 2 == 0 {
            SyncClass::LocalOnly
        } else {
            SyncClass::Sync
        };
        repo.set_sync_class("/data/cache", class).unwrap();

        last_pkg = vec![Hash::from([cycle as u8; 32])];
        repo.save_package_revisions(&last_pkg).unwrap();

        last_policy = sample_policy(cycle);
        repo.save_policy(&last_policy).unwrap();

        let cur_arena = repo.volume_usage().active_arena;
        if cur_arena != last_arena {
            arena_flips += 1;
            last_arena = cur_arena;
        }
        last_primary = primary;
        last_secondary = secondary;
    }

    assert!(
        total_payload_written > 512 * 512 * 2,
        "test must write well over 2x total disk capacity ({total_payload_written} bytes)"
    );
    assert!(
        arena_flips >= 4,
        "expected multiple automatic ping-pong arena flips (0->1->0->1...), got {arena_flips}"
    );
    drop(repo);

    // Cold reopen must verify exact latest files & metadata with ZERO corruption!
    let reopened = disk.open();
    assert_eq!(reopened.list_branches(), vec![String::from("main")]);
    let view = WorkspaceOverlay::mount(0, &reopened, reopened.fs_root("main").unwrap()).unwrap();
    assert_eq!(view.read(&reopened, "/data/primary.bin").unwrap(), last_primary);
    assert_eq!(
        view.read(&reopened, "/data/secondary.bin").unwrap(),
        last_secondary
    );
    assert_eq!(
        reopened.backend().package_revisions(),
        Some(last_pkg.as_slice())
    );
    assert_eq!(reopened.policy(), Some(&last_policy));
    assert_eq!(
        reopened.effective_sync_class("/data/cache/item"),
        SyncClass::LocalOnly
    );
}

#[test]
fn online_and_offline_dynamic_volume_expansion_and_rebalancing() {
    // --- Stage 1: Start on tiny 512-sector volume and compact onto Arena 1 ([257, 512)) ---
    let disk = FaultInjectDisk::blank(512);
    let mut repo = disk.open();
    let mut ov = WorkspaceOverlay::empty(0);
    ov.mkdir("/data", 1).unwrap();
    let seed_blob = pseudo_random(20 * 1024, 0xE001);
    ov.write("/data/seed.bin", &seed_blob, 10).unwrap();
    ov.commit(&mut repo).unwrap();
    let pkg = vec![Hash::from([0x55; 32])];
    repo.save_package_revisions(&pkg).unwrap();
    let pol1 = sample_policy(1);
    repo.save_policy(&pol1).unwrap();
    repo.set_sync_class("/data/tmp", SyncClass::LocalOnly).unwrap();

    // Compact Arena 0 -> Arena 1 (`[257, 512)`)
    let s1 = repo.gc_and_compact().unwrap();
    assert!(s1.compacted);
    let u1 = repo.volume_usage();
    assert_eq!(u1.total_sectors, 512);
    assert_eq!(u1.active_arena, 1);
    assert_eq!(repo.backend().root_header().arena_start, 257);
    assert_eq!(repo.backend().root_header().arena_end, 512);

    // --- Stage 2: Online expansion 512 -> 2048 sectors while on upper Arena 1 ---
    disk.grow_to(2048);
    assert_eq!(repo.sync_volume_capacity(), 2048);
    let u2 = repo.volume_usage();
    assert_eq!(u2.total_sectors, 2048);
    assert_eq!(u2.active_arena, 1);
    // Upper Arena 1 immediately extended to 2048 so writes can use expanded space immediately!
    assert_eq!(repo.backend().root_header().arena_start, 257);
    assert_eq!(repo.backend().root_header().arena_end, 2048);
    assert_eq!(u2.arena_sectors, 2048 - 257);

    // Write ~420 KiB (> 840 sectors — far exceeding original 512-sector disk!) immediately
    // WITHOUT waiting for compaction; active data `[257, ~1150)` now straddles `new_mid = 1025`!
    let big_a = pseudo_random(210 * 1024, 0xE003);
    let big_b = pseudo_random(210 * 1024, 0xE007);
    ov.write("/data/big_a.bin", &big_a, 20).unwrap();
    ov.write("/data/big_b.bin", &big_b, 21).unwrap();
    ov.commit(&mut repo).unwrap();

    let hdr_straddle = repo.backend().root_header();
    assert_eq!(hdr_straddle.arena_start, 257);
    assert!(
        hdr_straddle.next_sector > 1025,
        "expected active data to straddle new_mid=1025, got next_sector={}",
        hdr_straddle.next_sector
    );

    // Overwrite big_b with a small file so live data shrinks (~230 KiB ≈ 460 sectors),
    // then compact from the straddling active region -> MUST pick strictly disjoint free region!
    let small_b = pseudo_random(8 * 1024, 0xE00B);
    ov.write("/data/big_b.bin", &small_b, 22).unwrap();
    ov.commit(&mut repo).unwrap();

    let hdr_before_straddle_gc = repo.backend().root_header();
    disk.reset_counters();
    let s_straddle = repo.gc_and_compact().unwrap();
    assert!(s_straddle.compacted);
    assert!(s_straddle.reclaimed_bytes >= 200 * 1024);
    // Verify ZERO writes touched the old straddling live region!
    for lba in disk.write_log() {
        assert!(
            !(hdr_before_straddle_gc.arena_start..hdr_before_straddle_gc.next_sector).contains(&lba),
            "post-growth straddle compaction touched active sector {lba} in {}..{}",
            hdr_before_straddle_gc.arena_start,
            hdr_before_straddle_gc.next_sector
        );
    }

    // Subsequent compaction self-rebalances cleanly onto balanced `[2, 1025)` / `[1025, 2048)`!
    let s_rebal = repo.gc_and_compact().unwrap();
    assert!(s_rebal.compacted);
    let hdr_rebal = repo.backend().root_header();
    assert_eq!(
        hdr_rebal.arena_end - hdr_rebal.arena_start,
        1023,
        "expected balanced 1023-sector arena on 2048-sector volume, got {hdr_rebal:?}"
    );
    drop(repo);

    // --- Stage 3: Offline expansion 2048 -> 4096 sectors + cold reopen + fault-injected compaction ---
    disk.grow_to(4096);
    let mut reopened_4k = disk.open();
    assert_eq!(reopened_4k.volume_usage().total_sectors, 4096);

    // Verify all data survived both online and offline expansion intact
    let view_4k =
        WorkspaceOverlay::mount(0, &reopened_4k, reopened_4k.fs_root("main").unwrap()).unwrap();
    assert_eq!(view_4k.read(&reopened_4k, "/data/seed.bin").unwrap(), seed_blob);
    assert_eq!(view_4k.read(&reopened_4k, "/data/big_a.bin").unwrap(), big_a);
    assert_eq!(view_4k.read(&reopened_4k, "/data/big_b.bin").unwrap(), small_b);
    assert_eq!(
        reopened_4k.backend().package_revisions(),
        Some(pkg.as_slice())
    );
    assert_eq!(reopened_4k.policy(), Some(&pol1));

    // Write another ~600 KiB (far larger than original 512-sector disk & 2048-sector arena!),
    // triggering rebalancing onto the 4096-sector volume (`arena_sectors = 2047`)!
    let mut ov_4k = view_4k;
    let huge_600k = pseudo_random(600 * 1024, 0xE005);
    ov_4k.write("/data/huge_600k.bin", &huge_600k, 30).unwrap();
    ov_4k.rm("/data/big_a.bin", 31).unwrap();
    ov_4k.commit(&mut reopened_4k).unwrap();

    let pol2 = sample_policy(2);
    reopened_4k.save_policy(&pol2).unwrap();
    let pre_4k_hdr = reopened_4k.backend().root_header();
    drop(reopened_4k);

    // Inject power-loss fault halfway through post-growth compaction on 4096-sector disk!
    let img_4k = disk.snapshot_image();
    let probe_4k = FaultInjectDisk::from_image(img_4k.clone());
    let mut pr_4k = probe_4k.open();
    probe_4k.reset_counters();
    let _ = pr_4k.gc_and_compact().unwrap();
    let writes_4k = probe_4k.write_count();
    drop(pr_4k);

    for cut_at in [1, writes_4k / 2, writes_4k - 1, writes_4k] {
        let cut = FaultInjectDisk::from_image(img_4k.clone());
        let mut r = cut.open();
        cut.reset_counters();
        cut.fail_on_write(cut_at, 120);
        assert!(r.gc_and_compact().is_err(), "post-growth cut_at={cut_at}");
        drop(r);

        cut.clear_fault();
        let rec = cut.open();
        assert_eq!(rec.backend().root_header(), pre_4k_hdr);
        let rv = WorkspaceOverlay::mount(0, &rec, rec.fs_root("main").unwrap()).unwrap();
        assert_eq!(rv.read(&rec, "/data/huge_600k.bin").unwrap(), huge_600k);
        assert_eq!(rec.policy(), Some(&pol2));
    }

    // Complete clean compaction on 4096-sector disk & verify balanced 2047-sector arenas
    let mut final_4k = disk.open();
    final_4k.gc_and_compact().unwrap();
    final_4k.gc_and_compact().unwrap();
    let final_usage = final_4k.volume_usage();
    assert_eq!(final_usage.total_sectors, 4096);
    assert_eq!(final_usage.arena_sectors, 2047);
    drop(final_4k);

    let verified = disk.open();
    assert_eq!(verified.volume_usage().total_sectors, 4096);
    assert_eq!(verified.volume_usage().arena_sectors, 2047);
    let fv = WorkspaceOverlay::mount(0, &verified, verified.fs_root("main").unwrap()).unwrap();
    assert_eq!(fv.read(&verified, "/data/seed.bin").unwrap(), seed_blob);
    assert_eq!(fv.read(&verified, "/data/big_b.bin").unwrap(), small_b);
    assert_eq!(fv.read(&verified, "/data/huge_600k.bin").unwrap(), huge_600k);
    assert!(matches!(
        fv.read(&verified, "/data/big_a.bin"),
        Err(FsError::NotFound { .. })
    ));
    assert_eq!(verified.policy(), Some(&pol2));

    // --- Stage 4: Tiny single-arena volume (16 sectors) graduates to dual-arena on growth! ---
    let tiny = FaultInjectDisk::blank(16);
    let mut tr = tiny.open();
    let saved = tr.commit_fs_root(b"tiny-init").unwrap().commit.address();
    // On 16-sector disk, compaction fails with NoSpace because no second arena exists yet
    assert_eq!(
        tr.gc_and_compact(),
        Err(Error::Backend(BackendError::NoSpace))
    );
    // Grow online to 512 sectors -> graduates cleanly to dual-arena compaction!
    tiny.grow_to(512);
    assert_eq!(tr.sync_volume_capacity(), 512);
    let grad = tr.gc_and_compact().unwrap();
    assert!(grad.compacted);
    assert_eq!(tr.volume_usage().total_sectors, 512);
    assert_eq!(tr.volume_usage().active_arena, 1);
    drop(tr);
    let tr_reopen = tiny.open();
    assert_eq!(tr_reopen.checkout(&saved).unwrap(), b"tiny-init");
}

#[test]
fn legacy_v1_root_backwards_compatibility_and_seamless_upgrade() {
    // Build a volume normally first, then rewrite Root 0 into an authentic legacy v1 root
    // (generation == 0, arena_start == 0, arena_end == 0, tail_digest == [0; 32], only magic + end + checksum)
    // and clear Root 1 so open() exercises the exact legacy v1 replay path!
    let disk = FaultInjectDisk::blank(256);
    let mut repo = disk.open();
    let mut ov = WorkspaceOverlay::empty(0);
    ov.mkdir("/legacy", 1).unwrap();
    ov.write("/legacy/v1.txt", b"legacy-v1-data", 10).unwrap();
    ov.commit(&mut repo).unwrap();
    let pkgs = vec![Hash::from([0x33; 32])];
    repo.save_package_revisions(&pkgs).unwrap();
    repo.set_sync_class("/legacy/local", SyncClass::LocalOnly)
        .unwrap();
    let pol = sample_policy(1);
    repo.save_policy(&pol).unwrap();
    let legacy_end = repo.backend().root_header().next_sector;
    drop(repo);

    // Overwrite Sector 0 with exact legacy v1 root bytes and zero Sector 1
    {
        let mut sectors = disk.0.sectors.borrow_mut();
        let mut v1_root = [0u8; 512];
        v1_root[..8].copy_from_slice(b"LOREseg1");
        v1_root[8..16].copy_from_slice(&legacy_end.to_le_bytes());
        let digest = blake3::hash(&v1_root[..480]);
        v1_root[480..].copy_from_slice(digest.as_bytes());
        sectors[0] = v1_root;
        sectors[1] = [0u8; 512];
    }

    // Open legacy v1 volume with new code -> 100% readable!
    let mut upgraded = disk.open();
    assert_eq!(upgraded.backend().root_header().generation, 0);
    assert_eq!(upgraded.backend().root_header().arena_start, 2);
    assert_eq!(upgraded.backend().root_header().next_sector, legacy_end);
    assert_eq!(upgraded.backend().package_revisions(), Some(pkgs.as_slice()));
    assert_eq!(upgraded.policy(), Some(&pol));
    assert_eq!(
        upgraded.effective_sync_class("/legacy/local/x"),
        SyncClass::LocalOnly
    );

    // Append new write (upgrades root to generation = 1 with full tail_digest!)
    let mut up_ov = WorkspaceOverlay::mount(0, &upgraded, upgraded.fs_root("main").unwrap()).unwrap();
    assert_eq!(up_ov.read(&upgraded, "/legacy/v1.txt").unwrap(), b"legacy-v1-data");
    up_ov.write("/legacy/v1.txt", b"upgraded-v2-data", 20).unwrap();
    up_ov.commit(&mut upgraded).unwrap();
    assert!(upgraded.backend().root_header().generation >= 1);

    // Compact into Arena 1 & cold reopen -> verifies tail_digest end-to-end!
    let stats = upgraded.gc_and_compact().unwrap();
    assert!(stats.compacted);
    assert!(stats.reclaimed_objects > 0);
    assert_eq!(upgraded.volume_usage().active_arena, 1);
    drop(upgraded);

    let verified = disk.open();
    assert_eq!(verified.volume_usage().active_arena, 1);
    let vv = WorkspaceOverlay::mount(0, &verified, verified.fs_root("main").unwrap()).unwrap();
    assert_eq!(vv.read(&verified, "/legacy/v1.txt").unwrap(), b"upgraded-v2-data");
    assert_eq!(verified.backend().package_revisions(), Some(pkgs.as_slice()));
    assert_eq!(verified.policy(), Some(&pol));

    // Tampering with tail_digest in the active root sector MUST fail open() cleanly!
    let hdr = verified.backend().root_header();
    drop(verified);
    {
        let mut sectors = disk.0.sectors.borrow_mut();
        for slot in 0..2 {
            let gen = u64::from_le_bytes(sectors[slot][16..24].try_into().unwrap());
            if gen == hdr.generation {
                sectors[slot][40] ^= 0xFF; // flip tail_digest bit
                let recomputed = blake3::hash(&sectors[slot][..480]);
                sectors[slot][480..].copy_from_slice(recomputed.as_bytes());
            } else {
                sectors[slot] = [0u8; 512]; // zero alternate root so only tampered root exists
            }
        }
    }
    assert!(Repo::open(disk.clone()).is_err());
}

#[test]
fn edge_cases_full_arena_delete_history_mode_archive_auto_compact_and_genuine_no_space() {
    // 1. GcMode::ReachableWithHistory preserves full commit history while reclaiming purged branches
    let disk_hist = FaultInjectDisk::blank(512);
    let mut r_hist = disk_hist.open();
    let c1 = r_hist.commit(b"rev-1").unwrap().commit.address();
    let c2 = r_hist.commit(b"rev-2").unwrap().commit.address();
    let c3 = r_hist.commit(b"rev-3").unwrap().commit.address();
    r_hist.create_branch("dead-side").unwrap();
    r_hist.switch_branch("dead-side").unwrap();
    let dead_c = r_hist
        .commit(&pseudo_random(12 * 1024, 0x1234))
        .unwrap()
        .commit
        .address();
    r_hist.switch_branch("main").unwrap();
    r_hist.delete_branch("dead-side").unwrap();

    let hist_stats = r_hist
        .gc_and_compact_with_mode(GcMode::ReachableWithHistory)
        .unwrap();
    assert!(hist_stats.compacted);
    assert!(hist_stats.reclaimed_objects > 0);
    assert!(!r_hist.backend().has(&dead_c).unwrap());
    let chain = r_hist.history("main").unwrap();
    assert_eq!(
        chain.iter().map(|c| c.address()).collect::<Vec<_>>(),
        vec![c3, c2, c1]
    );
    assert_eq!(r_hist.checkout(&c1).unwrap(), b"rev-1");
    assert_eq!(r_hist.checkout(&c2).unwrap(), b"rev-2");
    assert_eq!(r_hist.checkout(&c3).unwrap(), b"rev-3");
    drop(r_hist);

    // 2. Full-arena delete_branch succeeds atomically via compaction when 0 sectors remain!
    //    Disk = 128 sectors -> Arena 0 = [2, 65) = 63 sectors!
    let disk_del = FaultInjectDisk::blank(128);
    let mut r_del = disk_del.open();
    let mut ov_del = WorkspaceOverlay::empty(0);
    ov_del.write("/keep.txt", b"small-main", 1).unwrap();
    ov_del.commit(&mut r_del).unwrap();
    r_del.create_branch("fat").unwrap();
    r_del.switch_branch("fat").unwrap();
    let mut fat_ov = WorkspaceOverlay::mount(1, &r_del, r_del.fs_root("fat").unwrap()).unwrap();
    // Fill Arena 0 almost completely so even 1 extra sector hits NoSpace
    fat_ov.write("/fat.bin", &pseudo_random(24 * 1024, 0xFA77), 2).unwrap();
    fat_ov.commit(&mut r_del).unwrap();
    r_del.switch_branch("main").unwrap();
    // Pad remaining free sectors with small detached writes until 0 sectors remain in Arena 0
    let mut idx = 0u64;
    while r_del.volume_usage().used_sectors < r_del.volume_usage().arena_sectors {
        let _ = r_del.put_detached(&idx.to_le_bytes());
        idx += 1;
        if r_del.volume_usage().active_arena != 0 {
            break;
        }
    }
    // Even if Arena 0 is 100% full, delete_branch("fat") succeeds atomically & reclaims space!
    r_del.delete_branch("fat").unwrap();
    assert_eq!(r_del.list_branches(), vec![String::from("main")]);
    drop(r_del);
    let rec_del = disk_del.open();
    assert_eq!(rec_del.list_branches(), vec![String::from("main")]);
    let rec_ov = WorkspaceOverlay::mount(0, &rec_del, rec_del.fs_root("main").unwrap()).unwrap();
    assert_eq!(rec_ov.read(&rec_del, "/keep.txt").unwrap(), b"small-main");

    // 3. Genuine OutOfSpace when live set + new write truly exceeds arena capacity
    //    leaves existing committed data 100% intact!
    let disk_full = FaultInjectDisk::blank(128); // 63 sectors = ~31.5 KiB per arena
    let mut r_full = disk_full.open();
    let keep = pseudo_random(18 * 1024, 0x5A5A);
    let mut ov_f = WorkspaceOverlay::empty(0);
    ov_f.write("/keep.bin", &keep, 1).unwrap();
    ov_f.commit(&mut r_full).unwrap();
    // Attempt to add a 28 KiB file alongside the 18 KiB live file (> 31.5 KiB arena!) -> must fail NoSpace
    ov_f.write("/too_big.bin", &pseudo_random(28 * 1024, 0xBAD1), 2)
        .unwrap();
    assert_eq!(
        ov_f.commit(&mut r_full),
        Err(FsError::Store(Error::Backend(BackendError::NoSpace)))
    );
    drop(r_full);
    let rec_full = disk_full.open();
    let fv = WorkspaceOverlay::mount(0, &rec_full, rec_full.fs_root("main").unwrap()).unwrap();
    assert_eq!(fv.read(&rec_full, "/keep.bin").unwrap(), keep);
    assert!(matches!(
        fv.read(&rec_full, "/too_big.bin"),
        Err(FsError::NotFound { .. })
    ));

    // 4. import_archive transparently triggers auto-compact when arena is full of dead versions!
    let mut src = Repo::new(MemBackend::new());
    let mut src_ov = WorkspaceOverlay::empty(0);
    let incoming = pseudo_random(20 * 1024, 0xA9C1);
    src_ov.write("/imported.bin", &incoming, 10).unwrap();
    src_ov.commit(&mut src).unwrap();
    let (arc, _) = export_archive(&mut src, "main").unwrap();

    let disk_imp = FaultInjectDisk::blank(256); // 127 sectors = ~63.5 KiB per arena
    let mut dst = disk_imp.open();
    let mut dst_ov = WorkspaceOverlay::empty(0);
    // Fill Arena 0 with overwritten dead versions
    for i in 0u64..4 {
        dst_ov
            .write("/churn.bin", &pseudo_random(12 * 1024, 0x7000 + i), i + 1)
            .unwrap();
        dst_ov.commit(&mut dst).unwrap();
    }
    // Now import a 20 KiB archive -> auto-compacts dead churn versions and succeeds cleanly!
    import_archive(&mut dst, &arc, "shadow/remote-arc").unwrap();
    drop(dst);
    let rec_imp = disk_imp.open();
    let iv = WorkspaceOverlay::mount(
        0,
        &rec_imp,
        rec_imp.fs_root("shadow/remote-arc").unwrap(),
    )
    .unwrap();
    assert_eq!(iv.read(&rec_imp, "/imported.bin").unwrap(), incoming);
}

#[test]
fn mid_overlay_commit_auto_compact_preserves_staged_files_and_arena0_online_growth() {
    // 1. Force auto-compaction BETWEEN File 1 and File 2 of a SINGLE WorkspaceOverlay::commit
    //    on a tiny 512-sector disk (arena = 255 sectors = 127.5 KiB).
    let disk = FaultInjectDisk::blank(512);
    let mut repo = disk.open();
    let mut ov = WorkspaceOverlay::empty(0);
    ov.mkdir("/batch", 1).unwrap();

    // Create ~80 KiB of dead overwritten versions + ~12 KiB live baseline (~95 KiB used in Arena 0)
    for v in 0u64..3 {
        ov.write("/batch/churn.bin", &pseudo_random(26 * 1024, 0xF100 + v), v + 1)
            .unwrap();
        ov.commit(&mut repo).unwrap();
    }
    let baseline_live = pseudo_random(10 * 1024, 0xF200);
    ov.write("/batch/churn.bin", &baseline_live, 10).unwrap();
    ov.commit(&mut repo).unwrap();
    assert_eq!(
        repo.volume_usage().active_arena,
        0,
        "precondition: Arena 0 still active with dead churn"
    );
    let free_before = repo.volume_usage().arena_sectors - repo.volume_usage().used_sectors;
    assert!(
        free_before < 90,
        "expected Arena 0 nearly full (< 45 KiB free), got {free_before} free sectors"
    );

    // Single overlay commit writing TWO 24 KiB files (48 KiB > remaining free space in Arena 0!):
    // File 1 fits in Arena 0 as a staged detached commit; File 2 overflows Arena 0 and triggers
    // auto-compaction into Arena 1! Staged File 1 MUST survive compaction intact!
    let file1 = pseudo_random(24 * 1024, 0xF301);
    let file2 = pseudo_random(24 * 1024, 0xF302);
    ov.write("/batch/f1.bin", &file1, 20).unwrap();
    ov.write("/batch/f2.bin", &file2, 21).unwrap();
    ov.commit(&mut repo).unwrap();
    assert_eq!(
        repo.volume_usage().active_arena,
        1,
        "mid-commit auto-compaction must have flipped to Arena 1"
    );
    drop(repo);

    // Cold reopen must read BOTH staged files and baseline byte-for-byte!
    let reopened = disk.open();
    let view = WorkspaceOverlay::mount(0, &reopened, reopened.fs_root("main").unwrap()).unwrap();
    assert_eq!(view.read(&reopened, "/batch/churn.bin").unwrap(), baseline_live);
    assert_eq!(view.read(&reopened, "/batch/f1.bin").unwrap(), file1);
    assert_eq!(view.read(&reopened, "/batch/f2.bin").unwrap(), file2);
    drop(reopened);

    // 2. Online expansion while active_arena == 0, immediately followed by a single write
    //    LARGER than the entire original 512-sector disk!
    let grow_disk = FaultInjectDisk::blank(512);
    let mut r = grow_disk.open();
    let mut gov = WorkspaceOverlay::empty(0);
    gov.write("/init.txt", b"started-on-512", 1).unwrap();
    gov.commit(&mut r).unwrap();
    assert_eq!(r.volume_usage().active_arena, 0);

    grow_disk.grow_to(2048);
    assert_eq!(r.sync_volume_capacity(), 2048);

    // Write a 320 KiB (~640 sectors > entire original 512-sector disk!) file immediately:
    // auto-compaction rebalances onto `[1025, 2048)` (1023 sectors) and write succeeds transparently!
    let big_320k = pseudo_random(320 * 1024, 0xF400);
    gov.write("/big_320k.bin", &big_320k, 2).unwrap();
    gov.commit(&mut r).unwrap();
    assert_eq!(r.volume_usage().active_arena, 1);
    assert_eq!(r.volume_usage().arena_sectors, 1023);
    drop(r);

    let rec = grow_disk.open();
    assert_eq!(rec.volume_usage().total_sectors, 2048);
    let rv = WorkspaceOverlay::mount(0, &rec, rec.fs_root("main").unwrap()).unwrap();
    assert_eq!(rv.read(&rec, "/init.txt").unwrap(), b"started-on-512");
    assert_eq!(rv.read(&rec, "/big_320k.bin").unwrap(), big_320k);
}

