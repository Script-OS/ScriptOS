//! Host unit & integration tests for:
//! 1. Crash-safe S2 Policy & Custom CAP Template persistence (`policy_store` + `RecordKind::Policy = 6`).
//! 2. 32-byte cross-VM mailbox framing (`chan_sync`) & full 2-VM (`ws 0` <-> `ws 1`) incremental BLAKE3 CAS sync.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use lore_store::segment::{RecordKind, SectorIo, SegmentBackend, RECORD_POLICY};
use lore_store::{
    apply_delta, build_advertisement, compute_want_list, decode_advertisement, decode_policy,
    decode_want_list, encode_advertisement, encode_delta, encode_policy, encode_want_list,
    is_valid_template_name, BackendError, ChanFramer, ChanReassembler, Error, FsError, Hash,
    InitMode, MemBackend, PersistedPolicy, PersistedTemplate, Repo, StoreBackend,
    SyncAdvertisement, SyncClass, WorkspaceOverlay, CHAN_FRAME_MAGIC, CHAN_FRAME_MAX,
    CHAN_HEADER_LEN, CHAN_PAYLOAD_MAX, FLAG_FIRST, FLAG_LAST, KIND_CHUNK, KIND_COMMIT,
    KIND_MANIFEST, MAX_PERSISTED_TEMPLATES, MAX_SYNC_MESSAGE_BYTES, MAX_TEMPLATE_NAME_LEN, MSG_ACK,
    MSG_ADVERTISE, MSG_DELTA, MSG_ERR, MSG_WANT, POLICY_FORMAT_VERSION, POLICY_HEADER_LEN,
    init_branch_from_template,
};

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

fn tpl(name: &str, caps: u32, ttl_ms: u32) -> PersistedTemplate {
    PersistedTemplate {
        name: String::from(name),
        caps,
        ttl_ms,
    }
}

/// Simulated `hivebase` 32-byte bounded `ws_send` / `ws_recv` mailbox.
#[derive(Default)]
struct BoundedMailbox {
    queue: VecDeque<Vec<u8>>,
    total_frames: usize,
    total_bytes: usize,
}

impl BoundedMailbox {
    fn send(&mut self, frame: &[u8]) {
        assert!(
            !frame.is_empty() && frame.len() <= CHAN_FRAME_MAX,
            "mailbox frame must be 1..=32 bytes, got {}",
            frame.len()
        );
        self.total_frames += 1;
        self.total_bytes += frame.len();
        self.queue.push_back(frame.to_vec());
    }

    fn recv(&mut self) -> Option<Vec<u8>> {
        let frame = self.queue.pop_front()?;
        assert!(
            !frame.is_empty() && frame.len() <= CHAN_FRAME_MAX,
            "mailbox recv frame out of bounds: {}",
            frame.len()
        );
        Some(frame)
    }

    fn send_message(&mut self, msg_kind: u8, payload: &[u8]) -> usize {
        let frames = ChanFramer::frame_message(msg_kind, payload).unwrap();
        let count = frames.len();
        for f in &frames {
            self.send(f);
        }
        count
    }

    fn recv_message(&mut self, reassembler: &mut ChanReassembler) -> (u8, Vec<u8>) {
        while let Some(frame) = self.recv() {
            if let Some(msg) = reassembler.push_frame(&frame).unwrap() {
                assert!(reassembler.is_idle());
                return msg;
            }
        }
        panic!("mailbox drained before complete message reassembled");
    }
}

#[test]
fn policy_encode_decode_roundtrip_canonical_sort_and_rejections() {
    // 1. Empty templates round-trip & exact wire header layout
    let empty = PersistedPolicy {
        max_safe_ttl_ms: 60_000,
        user_caps: 0x0000_003F,
        ws_quota_blocks: 128,
        allow_experimental: false,
        templates: Vec::new(),
    };
    let enc_empty = encode_policy(&empty).unwrap();
    assert_eq!(enc_empty.len(), POLICY_HEADER_LEN);
    assert_eq!(enc_empty[0], POLICY_FORMAT_VERSION);
    assert_eq!(enc_empty[1], 0);
    assert_eq!(&enc_empty[2..4], &[0, 0]);
    assert_eq!(&enc_empty[4..8], &60_000u32.to_le_bytes());
    assert_eq!(&enc_empty[8..12], &0x0000_003Fu32.to_le_bytes());
    assert_eq!(&enc_empty[12..16], &128u32.to_le_bytes());
    assert_eq!(enc_empty[16], 0);
    assert_eq!(decode_policy(&enc_empty).unwrap(), empty);

    // 2. Canonical template sorting + max templates (9) + max name length (24) + u32 boundaries
    let max_name = "AbCd_0123-4567_89XyZ-012";
    assert_eq!(max_name.len(), MAX_TEMPLATE_NAME_LEN);
    assert!(is_valid_template_name(max_name));

    let unsorted = PersistedPolicy {
        max_safe_ttl_ms: u32::MAX,
        user_caps: 0xDEAD_BEEF,
        ws_quota_blocks: 0,
        allow_experimental: true,
        templates: vec![
            tpl("z-last", 1, 100),
            tpl(max_name, u32::MAX, u32::MAX),
            tpl("a_first", 0, 0),
            tpl("m-mid", 0x55AA, 5000),
            tpl("b2", 2, 20),
            tpl("c3", 3, 30),
            tpl("d4", 4, 40),
            tpl("e5", 5, 50),
            tpl("f6", 6, 60),
        ],
    };
    assert_eq!(unsorted.templates.len(), MAX_PERSISTED_TEMPLATES);
    let mut reordered = unsorted.clone();
    reordered.templates.reverse();

    let enc_a = encode_policy(&unsorted).unwrap();
    let enc_b = encode_policy(&reordered).unwrap();
    assert_eq!(enc_a, enc_b, "canonical encoding must be permutation-invariant");

    let decoded = decode_policy(&enc_a).unwrap();
    assert!(decoded.allow_experimental);
    assert_eq!(decoded.max_safe_ttl_ms, u32::MAX);
    assert_eq!(decoded.user_caps, 0xDEAD_BEEF);
    assert_eq!(decoded.ws_quota_blocks, 0);
    let names: Vec<&str> = decoded.templates.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        vec![max_name, "a_first", "b2", "c3", "d4", "e5", "f6", "m-mid", "z-last"]
    );

    // 3. Encode rejections
    let mut too_many = unsorted.clone();
    too_many.templates.push(tpl("tenth", 1, 1));
    assert!(matches!(encode_policy(&too_many), Err(Error::InvalidArg(_))));

    let mut dup = empty.clone();
    dup.templates = vec![tpl("net", 1, 10), tpl("fs", 2, 20), tpl("net", 3, 30)];
    assert!(matches!(encode_policy(&dup), Err(Error::InvalidArg(_))));

    for bad_name in [
        "",
        "this-name-is-25-chars-lon",
        "bad space",
        "bad/slash",
        "bad.dot",
        "bad\0nul",
        "bad!bang",
        "中文",
    ] {
        assert!(!is_valid_template_name(bad_name), "should reject {bad_name:?}");
        let mut p = empty.clone();
        p.templates = vec![tpl(bad_name, 1, 1)];
        assert!(
            matches!(encode_policy(&p), Err(Error::InvalidArg(_))),
            "encode should reject {bad_name:?}"
        );
    }

    // 4. Decode rejections on corrupted wire buffers
    let base_wire = encode_policy(&PersistedPolicy {
        max_safe_ttl_ms: 1000,
        user_caps: 7,
        ws_quota_blocks: 64,
        allow_experimental: true,
        templates: vec![tpl("alpha", 10, 20), tpl("beta", 30, 40)],
    })
    .unwrap();

    // Unknown version
    for bad_ver in [0u8, 2, 255] {
        let mut buf = base_wire.clone();
        buf[0] = bad_ver;
        assert!(matches!(decode_policy(&buf), Err(Error::MalformedObject { .. })));
    }

    // allow_experimental > 1
    let mut bad_allow = base_wire.clone();
    bad_allow[1] = 2;
    assert!(matches!(
        decode_policy(&bad_allow),
        Err(Error::MalformedObject { .. })
    ));

    // Non-zero reserved bytes
    let mut bad_res = base_wire.clone();
    bad_res[2] = 1;
    assert!(matches!(
        decode_policy(&bad_res),
        Err(Error::MalformedObject { .. })
    ));

    // template_count > MAX_PERSISTED_TEMPLATES
    let mut bad_cnt = base_wire.clone();
    bad_cnt[16] = (MAX_PERSISTED_TEMPLATES + 1) as u8;
    assert!(matches!(
        decode_policy(&bad_cnt),
        Err(Error::MalformedObject { .. })
    ));

    // Trailing garbage
    let mut trailing = base_wire.clone();
    trailing.push(0x00);
    assert!(matches!(
        decode_policy(&trailing),
        Err(Error::MalformedObject { .. })
    ));

    // Truncation at every prefix
    for cut in 0..base_wire.len() {
        assert!(
            matches!(decode_policy(&base_wire[..cut]), Err(Error::MalformedObject { .. })),
            "truncated len {cut} must fail"
        );
    }

    // Crafted wire with duplicate template names
    let mut dup_wire = Vec::new();
    dup_wire.push(POLICY_FORMAT_VERSION);
    dup_wire.push(0);
    dup_wire.extend_from_slice(&0u16.to_le_bytes());
    dup_wire.extend_from_slice(&1000u32.to_le_bytes());
    dup_wire.extend_from_slice(&1u32.to_le_bytes());
    dup_wire.extend_from_slice(&8u32.to_le_bytes());
    dup_wire.push(2); // 2 templates
    for _ in 0..2 {
        dup_wire.push(3);
        dup_wire.extend_from_slice(b"dup");
        dup_wire.extend_from_slice(&1u32.to_le_bytes());
        dup_wire.extend_from_slice(&2u32.to_le_bytes());
    }
    assert!(matches!(
        decode_policy(&dup_wire),
        Err(Error::MalformedObject { .. })
    ));

    // Crafted wire with invalid template char & invalid name_len (0 and 25)
    let mut bad_char_wire = enc_empty.clone();
    bad_char_wire[16] = 1;
    bad_char_wire.push(3);
    bad_char_wire.extend_from_slice(b"a/b");
    bad_char_wire.extend_from_slice(&1u32.to_le_bytes());
    bad_char_wire.extend_from_slice(&2u32.to_le_bytes());
    assert!(matches!(
        decode_policy(&bad_char_wire),
        Err(Error::MalformedObject { .. })
    ));

    let mut zero_len_wire = enc_empty.clone();
    zero_len_wire[16] = 1;
    zero_len_wire.push(0);
    zero_len_wire.extend_from_slice(&1u32.to_le_bytes());
    zero_len_wire.extend_from_slice(&2u32.to_le_bytes());
    assert!(matches!(
        decode_policy(&zero_len_wire),
        Err(Error::MalformedObject { .. })
    ));

    let mut over_len_wire = enc_empty.clone();
    over_len_wire[16] = 1;
    over_len_wire.push(25);
    over_len_wire.extend_from_slice(&[b'x'; 25]);
    over_len_wire.extend_from_slice(&1u32.to_le_bytes());
    over_len_wire.extend_from_slice(&2u32.to_le_bytes());
    assert!(matches!(
        decode_policy(&over_len_wire),
        Err(Error::MalformedObject { .. })
    ));
}

#[test]
fn segment_policy_cold_reboot_dedup_coexistence_and_crash_safety() {
    assert_eq!(RecordKind::Policy as u8, 6);
    assert_eq!(RECORD_POLICY, 6);

    let disk = Disk::blank(256);
    let mut repo = disk.open();
    assert_eq!(repo.policy(), None);
    assert_eq!(repo.backend().persisted_policy(), None);

    // Populate all existing record kinds (Object, Branch, Packages, BranchDelete, SyncMarker)
    let mut ov = WorkspaceOverlay::empty(0);
    ov.mkdir("/data", 1).unwrap();
    ov.mkdir("/data/cache", 1).unwrap();
    ov.write("/data/app.txt", b"hello-lore-seg", 2).unwrap();
    let root_rev = ov.commit(&mut repo).unwrap();

    let pkg_a = Hash::from([0x11; 32]);
    let pkg_b = Hash::from([0x22; 32]);
    repo.save_package_revisions(&[pkg_b, pkg_a]).unwrap();
    init_branch_from_template(&mut repo, "main", "ephemeral", InitMode::SharedBase, None).unwrap();
    repo.delete_branch("ephemeral").unwrap();
    repo.set_sync_class("/data/cache", SyncClass::LocalOnly)
        .unwrap();

    // Save initial Policy record with unsorted custom templates
    let policy_v1 = PersistedPolicy {
        max_safe_ttl_ms: 30_000,
        user_caps: 0x00FF,
        ws_quota_blocks: 256,
        allow_experimental: false,
        templates: vec![
            tpl("sandbox-ro", 0x0003, 5_000),
            tpl("dev_net", 0x001F, 15_000),
        ],
    };
    repo.save_policy(&policy_v1).unwrap();

    let expected_v1 = PersistedPolicy {
        templates: vec![
            tpl("dev_net", 0x001F, 15_000),
            tpl("sandbox-ro", 0x0003, 5_000),
        ],
        ..policy_v1.clone()
    };
    assert_eq!(repo.policy(), Some(&expected_v1));
    assert_eq!(
        repo.backend().persisted_policy(),
        Some(encode_policy(&policy_v1).unwrap().as_slice())
    );

    // Unchanged re-save (even with templates in reverse order) must write ZERO sectors!
    let writes_after_v1 = disk.0.writes.get();
    repo.save_policy(&expected_v1).unwrap();
    repo.save_policy(&policy_v1).unwrap();
    assert_eq!(
        disk.0.writes.get(),
        writes_after_v1,
        "deduplicated policy re-save must not write any sectors"
    );

    // Cold reboot #1: verify policy + all other 5 record kinds survive together!
    drop(repo);
    let mut reopened = disk.open();
    assert_eq!(reopened.policy(), Some(&expected_v1));
    assert_eq!(reopened.fs_root("main").unwrap(), root_rev);
    assert_eq!(reopened.backend().package_revisions(), Some(&[pkg_a, pkg_b][..]));
    assert!(matches!(
        reopened.fs_root("ephemeral"),
        Err(Error::BranchNotFound { .. })
    ));
    assert_eq!(
        reopened.effective_sync_class("/data/cache/tmp"),
        SyncClass::LocalOnly
    );

    // Re-saving unchanged policy after cold reboot ALSO deduplicates!
    let writes_after_reopen = disk.0.writes.get();
    reopened.save_policy(&policy_v1).unwrap();
    assert_eq!(
        disk.0.writes.get(),
        writes_after_reopen,
        "post-reboot deduplication must avoid writing unchanged policy"
    );

    // Update policy -> latest RECORD_POLICY must win on next cold reboot
    let policy_v2 = PersistedPolicy {
        max_safe_ttl_ms: 120_000,
        user_caps: 0x03FF,
        ws_quota_blocks: 512,
        allow_experimental: true,
        templates: vec![
            tpl("custom-sync", 0x007F, 45_000),
            tpl("dev_net", 0x003F, 30_000),
            tpl("minimal", 0x0001, 1_000),
        ],
    };
    reopened.save_policy(&policy_v2).unwrap();
    assert!(disk.0.writes.get() > writes_after_reopen);
    drop(reopened);

    let reopened_v2 = disk.open();
    assert_eq!(reopened_v2.policy(), Some(&policy_v2));
    let mounted = WorkspaceOverlay::mount(0, &reopened_v2, reopened_v2.fs_root("main").unwrap()).unwrap();
    assert_eq!(mounted.read(&reopened_v2, "/data/app.txt").unwrap(), b"hello-lore-seg");
    drop(reopened_v2);

    // Crash safety: interrupted sector write during save_policy preserves v2 and allows retry
    let baseline = disk.0.sectors.borrow().clone();
    let cut_disk = Disk::from_image(baseline);
    let mut r = cut_disk.open();
    let policy_v3 = PersistedPolicy {
        max_safe_ttl_ms: 90_000,
        user_caps: 0x01FF,
        ws_quota_blocks: 1024,
        allow_experimental: false,
        templates: vec![tpl("audit", 0x0005, 10_000)],
    };
    // Interrupt the root publication sector write (2nd write of single-sector record)
    cut_disk.0.cut.set(Some((2, 64)));
    assert!(r.save_policy(&policy_v3).is_err());
    assert_eq!(r.policy(), Some(&policy_v2));
    // Later unrelated commit must not resurrect torn policy_v3
    r.commit(b"unrelated").unwrap();
    drop(r);

    let mut recovered = cut_disk.open();
    assert_eq!(recovered.policy(), Some(&policy_v2));
    // Retry succeeds cleanly and survives reboot
    recovered.save_policy(&policy_v3).unwrap();
    drop(recovered);
    assert_eq!(cut_disk.open().policy(), Some(&policy_v3));

    // Corrupting a byte inside a committed POLICY record fails open() cleanly without overwriting
    let corrupt_disk = Disk::blank(16);
    {
        let mut r = corrupt_disk.open();
        r.save_policy(&policy_v1).unwrap();
    }
    // First record starts at sector 2 (LBA = 2); flip a payload byte past the 72-byte header
    corrupt_disk.0.sectors.borrow_mut()[2][72] ^= 0x01;
    let writes_before = corrupt_disk.0.writes.get();
    assert!(Repo::open(corrupt_disk.clone()).is_err());
    assert_eq!(corrupt_disk.0.writes.get(), writes_before);

    // Out-of-space on tiny disk (2 root sectors + 1 data sector) preserves previously committed policy
    let tiny = Disk::blank(3);
    {
        let mut r = tiny.open();
        r.save_policy(&policy_v1).unwrap();
        assert_eq!(
            r.save_policy(&policy_v2),
            Err(Error::Backend(BackendError::NoSpace))
        );
        assert_eq!(r.policy(), Some(&expected_v1));
    }
    assert_eq!(tiny.open().policy(), Some(&expected_v1));

    // MemBackend stores & restores persisted policy too
    let mut mem = MemBackend::new();
    let encoded = encode_policy(&policy_v2).unwrap();
    mem.put_policy(&encoded).unwrap();
    assert_eq!(mem.persisted_policy(), Some(encoded.as_slice()));
    let mem_repo = Repo::new(mem);
    assert_eq!(mem_repo.policy(), Some(&policy_v2));
}

#[test]
fn chan_framer_and_wire_codec_boundaries() {
    // 0-byte payload produces a single 8-byte valid frame
    let ack_frames = ChanFramer::frame_message(MSG_ACK, &[]).unwrap();
    assert_eq!(ack_frames.len(), 1);
    assert_eq!(ack_frames[0].len(), CHAN_HEADER_LEN);
    assert_eq!(&ack_frames[0][0..2], CHAN_FRAME_MAGIC);
    assert_eq!(ack_frames[0][2], MSG_ACK);
    assert_eq!(ack_frames[0][3], FLAG_FIRST | FLAG_LAST);
    assert_eq!(&ack_frames[0][4..6], &0u16.to_le_bytes());
    assert_eq!(&ack_frames[0][6..8], &1u16.to_le_bytes());

    let mut rx = ChanReassembler::new();
    assert_eq!(rx.push_frame(&ack_frames[0]).unwrap(), Some((MSG_ACK, Vec::new())));
    assert!(rx.is_idle());

    // Test exact boundary payload lengths: 1, 24, 25, 48, 49, and MAX_SYNC_MESSAGE_BYTES
    for len in [1usize, CHAN_PAYLOAD_MAX, CHAN_PAYLOAD_MAX + 1, 48, 49, MAX_SYNC_MESSAGE_BYTES] {
        let payload: Vec<u8> = (0..len).map(|i| ((i * 73 + 19) & 0xFF) as u8).collect();
        let frames = ChanFramer::frame_message(MSG_DELTA, &payload).unwrap();
        assert_eq!(frames.len(), len.div_ceil(CHAN_PAYLOAD_MAX));
        for (i, f) in frames.iter().enumerate() {
            assert!(f.len() >= CHAN_HEADER_LEN && f.len() <= CHAN_FRAME_MAX);
            assert_eq!(&f[0..2], CHAN_FRAME_MAGIC);
            assert_eq!(f[2], MSG_DELTA);
            let expected_flags = (if i == 0 { FLAG_FIRST } else { 0 })
                | (if i + 1 == frames.len() { FLAG_LAST } else { 0 });
            assert_eq!(f[3], expected_flags);
            let out = rx.push_frame(f).unwrap();
            if i + 1 == frames.len() {
                assert_eq!(out, Some((MSG_DELTA, payload.clone())));
                assert!(rx.is_idle());
            } else {
                assert_eq!(out, None);
                assert!(!rx.is_idle());
            }
        }
    }

    // Oversized payload & unknown msg_kind rejected by ChanFramer
    let too_big = vec![0xAAu8; MAX_SYNC_MESSAGE_BYTES + 1];
    assert!(matches!(
        ChanFramer::frame_message(MSG_DELTA, &too_big),
        Err(Error::InvalidArg(_))
    ));
    for bad_kind in [0u8, 6, 255] {
        assert!(matches!(
            ChanFramer::frame_message(bad_kind, b"hi"),
            Err(Error::InvalidArg(_))
        ));
    }

    // Advertisement & WantList wire round-trip + rejection checks
    let ad = SyncAdvertisement {
        branch: String::from("main"),
        seq: 42,
        filtered_fs_root: Hash::from([0xAB; 32]),
        object_hashes: vec![
            (KIND_CHUNK, Hash::from([0x01; 32])),
            (KIND_MANIFEST, Hash::from([0x02; 32])),
            (KIND_COMMIT, Hash::from([0x03; 32])),
        ],
    };
    let ad_bytes = encode_advertisement(&ad);
    assert_eq!(decode_advertisement(&ad_bytes).unwrap(), ad);

    // Corrupt ad: bad version, bad object kind, trailing byte, truncated
    let mut bad_ad = ad_bytes.clone();
    bad_ad[0] = 9;
    assert!(matches!(
        decode_advertisement(&bad_ad),
        Err(Error::MalformedObject { .. })
    ));
    let mut bad_ad_kind = ad_bytes.clone();
    let first_kind_off = 1 + 2 + 4 + 8 + 32 + 4;
    bad_ad_kind[first_kind_off] = 99;
    assert!(matches!(
        decode_advertisement(&bad_ad_kind),
        Err(Error::MalformedObject { .. })
    ));
    let mut trailing_ad = ad_bytes.clone();
    trailing_ad.push(0);
    assert!(matches!(
        decode_advertisement(&trailing_ad),
        Err(Error::MalformedObject { .. })
    ));
    assert!(matches!(
        decode_advertisement(&ad_bytes[..ad_bytes.len() - 1]),
        Err(Error::MalformedObject { .. })
    ));

    // WantList empty & non-empty round-trip + rejections
    let empty_want = encode_want_list(&[]);
    assert_eq!(decode_want_list(&empty_want).unwrap(), Vec::new());

    let want = vec![
        (KIND_CHUNK, Hash::from([0x10; 32])),
        (KIND_COMMIT, Hash::from([0x20; 32])),
    ];
    let want_bytes = encode_want_list(&want);
    assert_eq!(decode_want_list(&want_bytes).unwrap(), want);

    let mut bad_want_kind = want_bytes.clone();
    bad_want_kind[5] = 7;
    assert!(matches!(
        decode_want_list(&bad_want_kind),
        Err(Error::MalformedObject { .. })
    ));
    let mut bad_want_ver = want_bytes.clone();
    bad_want_ver[0] = 0;
    assert!(matches!(
        decode_want_list(&bad_want_ver),
        Err(Error::MalformedObject { .. })
    ));
    let mut bad_want_trailing = want_bytes.clone();
    bad_want_trailing.push(0xFF);
    assert!(matches!(
        decode_want_list(&bad_want_trailing),
        Err(Error::MalformedObject { .. })
    ));
    // Bogus huge count must fail O(1) without OOM
    let bogus_want = [1u8, 0xFF, 0xFF, 0xFF, 0x7F];
    assert!(matches!(
        decode_want_list(&bogus_want),
        Err(Error::MalformedObject { .. })
    ));
}

#[test]
fn two_vm_32byte_mailbox_incremental_cas_sync_and_lww_merge() {
    // Node A (ws 0) setup: stable large file + mutable file + .lww file + LocalOnly + /pkg private
    let mut ws0 = Repo::new(MemBackend::new());
    let mut ov0 = WorkspaceOverlay::empty(0);
    ov0.mkdir("/data", 1).unwrap();
    ov0.mkdir("/data/cache", 1).unwrap();
    ov0.mkdir("/pkg", 1).unwrap();
    ov0.mkdir("/pkg/vault", 1).unwrap();

    let stable_blob: Vec<u8> = (0..5_000).map(|i| ((i * 29 + 11) & 0xFF) as u8).collect();
    ov0.write("/data/stable.bin", &stable_blob, 10).unwrap();
    ov0.write("/data/notes.txt", b"ws0-v1", 11).unwrap();
    ov0.write("/data/config.lww", b"lww-from-ws0-t100", 100)
        .unwrap();
    ov0.write("/data/cache/local.secret", b"ws0-local-only-never-send", 12)
        .unwrap();
    ov0.write("/pkg/vault/priv.key", b"ws0-pkg-private-never-send", 13)
        .unwrap();
    let _ = ov0.commit(&mut ws0).unwrap();
    ws0.set_sync_class("/data/cache", SyncClass::LocalOnly)
        .unwrap();

    // Node B (ws 1) starts with an older local .lww value
    let mut ws1 = Repo::new(MemBackend::new());
    let mut ov1 = WorkspaceOverlay::empty(1);
    ov1.mkdir("/data", 1).unwrap();
    ov1.write("/data/config.lww", b"lww-from-ws1-t50", 50)
        .unwrap();
    let _ = ov1.commit(&mut ws1).unwrap();

    let mut ws0_to_ws1 = BoundedMailbox::default();
    let mut ws1_to_ws0 = BoundedMailbox::default();
    let mut rx0 = ChanReassembler::new();
    let mut rx1 = ChanReassembler::new();

    // Helper closure executing one complete 4-message pull-by-missing-hashes handshake over 32B mailboxes.
    let run_sync_round = |ws0: &mut Repo<MemBackend>,
                          ws1: &mut Repo<MemBackend>,
                          ws0_to_ws1: &mut BoundedMailbox,
                          ws1_to_ws0: &mut BoundedMailbox,
                          rx0: &mut ChanReassembler,
                          rx1: &mut ChanReassembler| {
        // Step 1: ws0 -> ws1 MSG_ADVERTISE
        let (ad, excluded) = build_advertisement(ws0, "main").unwrap();
        let ad_wire = encode_advertisement(&ad);
        let ad_frames = ws0_to_ws1.send_message(MSG_ADVERTISE, &ad_wire);

        // Step 2: ws1 receives MSG_ADVERTISE, computes want_list, sends MSG_WANT -> ws0
        let (kind, rx_ad_wire) = ws0_to_ws1.recv_message(rx1);
        assert_eq!(kind, MSG_ADVERTISE);
        let rx_ad = decode_advertisement(&rx_ad_wire).unwrap();
        assert_eq!(rx_ad, ad);
        let want = compute_want_list(ws1, &rx_ad);
        let want_wire = encode_want_list(&want);
        let want_frames = ws1_to_ws0.send_message(MSG_WANT, &want_wire);

        // Step 3: ws0 receives MSG_WANT, encodes minimal delta, sends MSG_DELTA -> ws1
        let (kind, rx_want_wire) = ws1_to_ws0.recv_message(rx0);
        assert_eq!(kind, MSG_WANT);
        let rx_want = decode_want_list(&rx_want_wire).unwrap();
        assert_eq!(rx_want, want);
        let delta = encode_delta(ws0, &ad, &rx_want).unwrap();
        assert!(
            !delta
                .windows(b"ws0-local-only-never-send".len())
                .any(|w| w == b"ws0-local-only-never-send"),
            "LocalOnly payload leaked over mailbox"
        );
        assert!(
            !delta
                .windows(b"ws0-pkg-private-never-send".len())
                .any(|w| w == b"ws0-pkg-private-never-send"),
            "/pkg private payload leaked over mailbox"
        );
        let delta_frames = ws0_to_ws1.send_message(MSG_DELTA, &delta);

        // Step 4: ws1 receives MSG_DELTA, applies to shadow/ws0 & merges into main, sends MSG_ACK -> ws0
        let (kind, rx_delta) = ws0_to_ws1.recv_message(rx1);
        assert_eq!(kind, MSG_DELTA);
        assert_eq!(rx_delta, delta);
        let stats = apply_delta(ws1, &rx_delta, "shadow/ws0", Some("main")).unwrap();
        ws1_to_ws0.send_message(MSG_ACK, &[]);
        let (ack_kind, ack_body) = ws1_to_ws0.recv_message(rx0);
        assert_eq!(ack_kind, MSG_ACK);
        assert!(ack_body.is_empty());

        (ad, excluded, want, stats, ad_frames, want_frames, delta_frames)
    };

    // --- Round 1: Initial full sync ---
    let (ad1, excluded1, want1, stats1, _, _, delta_frames_1) = run_sync_round(
        &mut ws0,
        &mut ws1,
        &mut ws0_to_ws1,
        &mut ws1_to_ws0,
        &mut rx0,
        &mut rx1,
    );
    assert_eq!(excluded1, 2); // LocalOnly + /pkg/vault/priv.key
    assert_eq!(want1.len(), ad1.object_hashes.len());
    assert_eq!(stats1.imported_new, want1.len());
    assert!(stats1.conflicts.is_empty());

    // shadow/ws0 is read-only and cannot be checked out directly
    assert!(matches!(
        ws1.switch_branch("shadow/ws0"),
        Err(Error::InvalidArg(_))
    ));

    let view1 = WorkspaceOverlay::mount(1, &ws1, ws1.fs_root("main").unwrap()).unwrap();
    assert_eq!(view1.read(&ws1, "/data/stable.bin").unwrap(), stable_blob);
    assert_eq!(view1.read(&ws1, "/data/notes.txt").unwrap(), b"ws0-v1");
    assert_eq!(
        view1.read(&ws1, "/data/config.lww").unwrap(),
        b"lww-from-ws0-t100"
    );
    assert!(matches!(
        view1.read(&ws1, "/data/cache/local.secret"),
        Err(FsError::NotFound { .. })
    ));
    assert!(matches!(
        view1.read(&ws1, "/pkg/vault/priv.key"),
        Err(FsError::NotFound { .. })
    ));

    // --- Round 2: Edit 1 file on ws0 -> incremental sync transmits ONLY delta objects! ---
    ov0.write("/data/notes.txt", b"ws0-v2-incremental", 200)
        .unwrap();
    ov0.write("/data/cache/local.secret", b"updated-local-only", 201)
        .unwrap();
    let _ = ov0.commit(&mut ws0).unwrap();

    let (ad2, excluded2, want2, stats2, _, _, delta_frames_2) = run_sync_round(
        &mut ws0,
        &mut ws1,
        &mut ws0_to_ws1,
        &mut ws1_to_ws0,
        &mut rx0,
        &mut rx1,
    );
    assert_eq!(excluded2, 2);
    assert!(
        want2.len() < ad2.object_hashes.len(),
        "incremental want ({}) must be strictly smaller than full advertised ({})",
        want2.len(),
        ad2.object_hashes.len()
    );
    assert!(
        delta_frames_2 * 3 < delta_frames_1,
        "incremental delta frames ({delta_frames_2}) must be dramatically fewer than initial ({delta_frames_1})"
    );
    assert_eq!(stats2.imported_new, want2.len());
    assert!(stats2.conflicts.is_empty());

    let view2 = WorkspaceOverlay::mount(1, &ws1, ws1.fs_root("main").unwrap()).unwrap();
    assert_eq!(
        view2.read(&ws1, "/data/notes.txt").unwrap(),
        b"ws0-v2-incremental"
    );
    assert_eq!(view2.read(&ws1, "/data/stable.bin").unwrap(), stable_blob);
    assert!(matches!(
        view2.read(&ws1, "/data/cache/local.secret"),
        Err(FsError::NotFound { .. })
    ));

    // --- Round 3: No changes -> empty want_list fits in a single 13-byte frame! ---
    let (_, _, want3, stats3, _, want_frames_3, _) = run_sync_round(
        &mut ws0,
        &mut ws1,
        &mut ws0_to_ws1,
        &mut ws1_to_ws0,
        &mut rx0,
        &mut rx1,
    );
    assert!(want3.is_empty());
    assert_eq!(want_frames_3, 1);
    assert_eq!(stats3.imported_new, 0);
    assert_eq!(stats3.total_objects, 0);
}

#[test]
fn adversarial_framing_and_corrupted_delta_never_wedge_or_pollute() {
    let mut rx = ChanReassembler::new();

    // Helper to build a valid 3-frame message
    let valid_payload = b"0123456789abcdef0123456789abcdef0123456789abcdefXYZ";
    let valid_frames = ChanFramer::frame_message(MSG_WANT, valid_payload).unwrap();
    assert_eq!(valid_frames.len(), 3);

    // 1. Out-of-order frame mid-stream (seq 0 then seq 2) -> error + clean reset!
    assert_eq!(rx.push_frame(&valid_frames[0]).unwrap(), None);
    assert!(!rx.is_idle());
    assert!(matches!(
        rx.push_frame(&valid_frames[2]),
        Err(Error::MalformedObject { .. })
    ));
    assert!(rx.is_idle(), "reassembler must reset after out-of-order frame");

    // Immediately verify reassembler is NOT wedged by feeding a valid message
    for (i, f) in valid_frames.iter().enumerate() {
        let res = rx.push_frame(f).unwrap();
        if i == 2 {
            assert_eq!(res, Some((MSG_WANT, valid_payload.to_vec())));
        } else {
            assert_eq!(res, None);
        }
    }

    // 2. Wrong magic
    let mut bad_magic = valid_frames[0].clone();
    bad_magic[0] = b'X';
    assert!(matches!(
        rx.push_frame(&bad_magic),
        Err(Error::MalformedObject { .. })
    ));
    assert!(rx.is_idle());

    // 3. Truncated (< 8B) and oversized (> 32B) frames
    assert!(matches!(
        rx.push_frame(&[b'S', b'M', MSG_ACK, FLAG_FIRST | FLAG_LAST, 0, 0, 1]),
        Err(Error::MalformedObject { .. })
    ));
    assert!(matches!(
        rx.push_frame(&[0u8; CHAN_FRAME_MAX + 1]),
        Err(Error::MalformedObject { .. })
    ));

    // 4. Unknown msg_kind & mid-stream msg_kind switch
    let mut bad_kind = valid_frames[0].clone();
    bad_kind[2] = 99;
    assert!(matches!(
        rx.push_frame(&bad_kind),
        Err(Error::MalformedObject { .. })
    ));

    assert_eq!(rx.push_frame(&valid_frames[0]).unwrap(), None);
    let mut switched_kind = valid_frames[1].clone();
    switched_kind[2] = MSG_DELTA;
    assert!(matches!(
        rx.push_frame(&switched_kind),
        Err(Error::MalformedObject { .. })
    ));
    assert!(rx.is_idle());

    // 5. Mid-stream total_frames mismatch
    assert_eq!(rx.push_frame(&valid_frames[0]).unwrap(), None);
    let mut bad_total = valid_frames[1].clone();
    bad_total[6..8].copy_from_slice(&4u16.to_le_bytes());
    assert!(matches!(
        rx.push_frame(&bad_total),
        Err(Error::MalformedObject { .. })
    ));
    assert!(rx.is_idle());

    // 6. total_frames == 0 and oversized total_frames (> MAX_SYNC_MESSAGE_BYTES + 24)
    let zero_total = [b'S', b'M', MSG_ERR, FLAG_FIRST | FLAG_LAST, 0, 0, 0, 0];
    assert!(matches!(
        rx.push_frame(&zero_total),
        Err(Error::MalformedObject { .. })
    ));

    let max_valid_frames = (MAX_SYNC_MESSAGE_BYTES / CHAN_PAYLOAD_MAX) as u16 + 1; // 2027
    let too_many_frames = max_valid_frames + 1; // 2028
    let mut oversized_hdr = [b'S', b'M', MSG_DELTA, FLAG_FIRST, 0, 0, 0, 0];
    oversized_hdr[6..8].copy_from_slice(&too_many_frames.to_le_bytes());
    assert!(matches!(
        rx.push_frame(&oversized_hdr),
        Err(Error::MalformedObject { .. })
    ));
    oversized_hdr[6..8].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(matches!(
        rx.push_frame(&oversized_hdr),
        Err(Error::MalformedObject { .. })
    ));

    // 7. 2027 full 24-byte frames = 48,648 > MAX_SYNC_MESSAGE_BYTES (48,640) -> rejected on final frame
    for seq in 0..max_valid_frames {
        let mut frame = vec![0u8; CHAN_FRAME_MAX];
        frame[0..2].copy_from_slice(CHAN_FRAME_MAGIC);
        frame[2] = MSG_DELTA;
        frame[3] = (if seq == 0 { FLAG_FIRST } else { 0 })
            | (if seq + 1 == max_valid_frames {
                FLAG_LAST
            } else {
                0
            });
        frame[4..6].copy_from_slice(&seq.to_le_bytes());
        frame[6..8].copy_from_slice(&max_valid_frames.to_le_bytes());
        let res = rx.push_frame(&frame);
        if seq + 1 == max_valid_frames {
            assert!(matches!(res, Err(Error::MalformedObject { .. })));
            assert!(rx.is_idle());
        } else {
            assert_eq!(res.unwrap(), None);
        }
    }

    // 8. Flag violations (unknown flag bit, missing FLAG_FIRST on seq 0, spurious FLAG_LAST)
    let mut bad_flag = valid_frames[0].clone();
    bad_flag[3] = FLAG_FIRST | 0x04;
    assert!(matches!(
        rx.push_frame(&bad_flag),
        Err(Error::MalformedObject { .. })
    ));
    let mut missing_first = valid_frames[0].clone();
    missing_first[3] = 0;
    assert!(matches!(
        rx.push_frame(&missing_first),
        Err(Error::MalformedObject { .. })
    ));
    // Starting mid-stream with seq = 1 when idle
    assert!(matches!(
        rx.push_frame(&valid_frames[1]),
        Err(Error::MalformedObject { .. })
    ));

    // 9. Corrupted byte inside a framed MSG_DELTA -> apply_delta rejects with ZERO pollution on Node B!
    let mut node_a = Repo::new(MemBackend::new());
    let mut ov_a = WorkspaceOverlay::empty(0);
    ov_a.mkdir("/data", 1).unwrap();
    ov_a.write("/data/secret.txt", b"integrity-protected-payload", 10)
        .unwrap();
    let _ = ov_a.commit(&mut node_a).unwrap();

    let (ad, _) = build_advertisement(&mut node_a, "main").unwrap();
    let delta = encode_delta(&node_a, &ad, &ad.object_hashes).unwrap();
    let mut frames = ChanFramer::frame_message(MSG_DELTA, &delta).unwrap();
    // Flip 1 bit in the payload of a middle frame
    let mid = frames.len() / 2;
    frames[mid][CHAN_HEADER_LEN] ^= 0x01;

    let mut reassembled = None;
    for f in &frames {
        if let Some(msg) = rx.push_frame(f).unwrap() {
            reassembled = Some(msg);
        }
    }
    let (kind, corrupted_delta) = reassembled.unwrap();
    assert_eq!(kind, MSG_DELTA);

    let mut node_b = Repo::new(MemBackend::new());
    let err = apply_delta(&mut node_b, &corrupted_delta, "shadow/ws0", Some("main")).unwrap_err();
    assert!(matches!(err, Error::HashMismatch { .. }), "got {err:?}");
    assert_eq!(node_b.object_count(), 0, "corrupted delta must not pollute CAS");
    assert!(node_b.fs_root("shadow/ws0").is_err());
    assert!(node_b.fs_root("main").unwrap().is_zero());
}
