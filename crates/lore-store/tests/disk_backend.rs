//! `DiskBackend` host 语义（去重 / 半区 claim / 重挂载可见）。
//! 当前仅 host-tested sector backend（MemSectors）；未来由正式
//! typed block data plane（DEV-1/STORE-1）接入。

use lore_store::backend::{DiskBackend, MemSectors, StoreBackend};
use lore_store::Hash;
use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

const TEST_CLAIM0: usize = 8;
const TEST_CLAIM1: usize = 12;
const TEST_USED0: usize = 16;

struct TestSectors {
    data: RefCell<Vec<u8>>,
    writes: Cell<usize>,
}

#[derive(Clone)]
struct CountingSectors(Rc<TestSectors>);

impl Deref for CountingSectors {
    type Target = TestSectors;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl TestSectors {
    fn new(sectors: usize, formatted: bool) -> CountingSectors {
        let disk = CountingSectors(Rc::new(Self {
            data: RefCell::new(vec![0; sectors * 512]),
            writes: Cell::new(0),
        }));
        if formatted {
            disk.set_u32(0, lore_store::backend::LORE_DISK_MAGIC);
            disk.set_u32(4, lore_store::backend::LORE_DISK_VERSION);
        }
        disk
    }

    fn set_u32(&self, offset: usize, value: u32) {
        self.data.borrow_mut()[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn set_u64(&self, offset: usize, value: u64) {
        self.data.borrow_mut()[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn get_u32(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.data.borrow()[offset..offset + 4].try_into().unwrap())
    }

    fn set_bytes(&self, offset: usize, bytes: &[u8]) {
        self.data.borrow_mut()[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
}

impl lore_store::SectorIo for CountingSectors {
    fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), lore_store::BackendError> {
        let offset = lba as usize * 512;
        let data = self.data.borrow();
        if offset + 512 > data.len() {
            return Err(lore_store::BackendError::new("test LBA out of range"));
        }
        buf.copy_from_slice(&data[offset..offset + 512]);
        Ok(())
    }

    fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), lore_store::BackendError> {
        let offset = lba as usize * 512;
        let mut data = self.data.borrow_mut();
        if offset + 512 > data.len() {
            return Err(lore_store::BackendError::new("test LBA out of range"));
        }
        data[offset..offset + 512].copy_from_slice(buf);
        self.writes.set(self.writes.get() + 1);
        Ok(())
    }

    fn sectors(&self) -> u64 {
        (self.data.borrow().len() / 512) as u64
    }
}

fn object_record(payload: &[u8]) -> Vec<u8> {
    let mut record = Vec::with_capacity(36 + payload.len());
    record.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    record.extend_from_slice(&h(7).as_bytes()[..]);
    record.extend_from_slice(payload);
    record
}

fn h(n: u8) -> Hash {
    let mut raw = [0u8; 32];
    raw[0] = n;
    Hash::from(raw)
}

#[test]
fn disk_shared_mem_two_parts() {
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Shared(Rc<RefCell<MemSectors>>);
    impl lore_store::SectorIo for Shared {
        fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), lore_store::BackendError> {
            self.0.borrow().read(lba, buf)
        }
        fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), lore_store::BackendError> {
            self.0.borrow().write(lba, buf)
        }
        fn sectors(&self) -> u64 {
            self.0.borrow().sectors()
        }
    }

    let inner = Rc::new(RefCell::new(MemSectors::with_magic(1024 * 1024)));
    let mut a = DiskBackend::mount(Shared(inner.clone())).unwrap();
    let mut b = DiskBackend::mount(Shared(inner.clone())).unwrap();
    assert_eq!(a.part(), 0);
    assert_eq!(b.part(), 1);
    assert_eq!(a.put(&h(1), b"from-a").unwrap(), true);
    assert_eq!(b.put(&h(2), b"from-b").unwrap(), true);
    assert_eq!(a.get(&h(1)).unwrap().unwrap(), b"from-a");
    assert!(a.get(&h(2)).unwrap().is_none());
    assert_eq!(b.get(&h(2)).unwrap().unwrap(), b"from-b");
    assert!(b.get(&h(1)).unwrap().is_none());

    drop(a);
    drop(b);
    assert!(DiskBackend::mount(Shared(inner)).is_err());
}

#[test]
fn disk_dedup_and_attach_remount() {
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Shared(Rc<RefCell<MemSectors>>);
    impl lore_store::SectorIo for Shared {
        fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), lore_store::BackendError> {
            self.0.borrow().read(lba, buf)
        }
        fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), lore_store::BackendError> {
            self.0.borrow().write(lba, buf)
        }
        fn sectors(&self) -> u64 {
            self.0.borrow().sectors()
        }
    }

    let inner = Rc::new(RefCell::new(MemSectors::with_magic(256 * 1024)));
    let mut store = DiskBackend::mount(Shared(inner.clone())).unwrap();
    let payload = b"hello-lore-disk";
    assert_eq!(store.put(&h(1), payload).unwrap(), true);
    assert_eq!(store.put(&h(1), payload).unwrap(), false);
    assert_eq!(store.stats().objects, 1);
    assert_eq!(store.stats().put_deduplicated, 1);
    drop(store);

    let again = DiskBackend::attach(Shared(inner), 0).unwrap();
    assert_eq!(again.part(), 0);
    assert_eq!(again.get(&h(1)).unwrap().unwrap(), payload);
    assert_eq!(again.stats().objects, 1);
}

#[test]
fn disk_mount_admission_validates_before_claim() {
    let bad_log = TestSectors::new(4, true); // 512-byte half partitions
    let record = object_record(b"abc"); // complete record: 39 bytes
    bad_log.set_bytes(512, &record);
    bad_log.set_bytes(512 + record.len(), &[0xaa]);
    bad_log.set_u64(TEST_USED0, (record.len() + 1) as u64);
    bad_log.set_u32(TEST_CLAIM1, 1);

    assert!(DiskBackend::mount(bad_log.clone()).is_err());
    assert_eq!(bad_log.get_u32(TEST_CLAIM0), 0);
    assert_eq!(bad_log.get_u32(TEST_CLAIM1), 1);
    assert_eq!(bad_log.writes.get(), 0, "bad log caused no sector writes");
    assert!(DiskBackend::mount(bad_log.clone()).is_err());
    assert_eq!(bad_log.get_u32(TEST_CLAIM0), 0, "retry retains part 0");

    // Repair the selected part and verify retry still chooses it.
    bad_log.set_u64(TEST_USED0, 0);
    let mounted = DiskBackend::mount(bad_log.clone()).unwrap();
    assert_eq!(mounted.part(), 0);
    assert_eq!(bad_log.get_u32(TEST_CLAIM0), 1);
    assert_eq!(bad_log.writes.get(), 1, "claim written after validation");
}

#[test]
fn disk_attach_and_mount_reject_invalid_superblock_admission() {
    let wrong_version = TestSectors::new(4, true);
    wrong_version.set_u32(4, 2);
    wrong_version.set_u32(TEST_CLAIM0, 1);
    assert!(DiskBackend::attach(wrong_version.clone(), 0).is_err());
    assert!(DiskBackend::mount(wrong_version.clone()).is_err());
    assert_eq!(wrong_version.writes.get(), 0);

    let unclaimed = TestSectors::new(4, true);
    assert!(DiskBackend::attach(unclaimed.clone(), 0).is_err());
    assert_eq!(unclaimed.writes.get(), 0);

    let invalid_claim = TestSectors::new(4, true);
    invalid_claim.set_u32(TEST_CLAIM0, 2);
    assert!(DiskBackend::attach(invalid_claim.clone(), 0).is_err());
    assert!(DiskBackend::mount(invalid_claim.clone()).is_err());
    assert_eq!(invalid_claim.writes.get(), 0);

    let oversized = TestSectors::new(4, true);
    oversized.set_u32(TEST_CLAIM0, 1);
    oversized.set_u64(TEST_USED0, 513);
    assert!(DiskBackend::attach(oversized.clone(), 0).is_err());
    assert_eq!(oversized.writes.get(), 0);

    let oversized_mount = TestSectors::new(4, true);
    oversized_mount.set_u64(TEST_USED0, 513);
    assert!(DiskBackend::mount(oversized_mount.clone()).is_err());
    assert_eq!(oversized_mount.writes.get(), 0);

    let legacy_unformatted = TestSectors::new(4, false);
    let formatted = DiskBackend::mount(legacy_unformatted.clone()).unwrap();
    assert_eq!(formatted.part(), 0);
    assert_eq!(
        legacy_unformatted.get_u32(0),
        lore_store::backend::LORE_DISK_MAGIC
    );
    assert_eq!(
        legacy_unformatted.get_u32(4),
        lore_store::backend::LORE_DISK_VERSION
    );
    assert_eq!(
        legacy_unformatted.writes.get(),
        2,
        "legacy autoformat plus claim"
    );
}

#[test]
fn disk_attach_requires_exact_complete_log_end() {
    let record = object_record(b"abc");
    for (used, extra) in [(record.len() + 1, Some(0xaa)), (35, None), (38, None)] {
        let disk = TestSectors::new(4, true);
        disk.set_u32(TEST_CLAIM0, 1);
        disk.set_bytes(512, &record);
        if let Some(byte) = extra {
            disk.set_bytes(512 + record.len(), &[byte]);
        }
        disk.set_u64(TEST_USED0, used as u64);
        assert!(DiskBackend::attach(disk.clone(), 0).is_err(), "used={used}");
        assert_eq!(disk.writes.get(), 0);
    }

    let valid = TestSectors::new(4, true);
    valid.set_u32(TEST_CLAIM0, 1);
    valid.set_bytes(512, &record);
    valid.set_u64(TEST_USED0, record.len() as u64);
    let attached = DiskBackend::attach(valid.clone(), 0).unwrap();
    assert_eq!(attached.get(&h(7)).unwrap().unwrap(), b"abc");
    assert_eq!(valid.writes.get(), 0, "valid attach is read-only");

    let at_capacity = TestSectors::new(4, true);
    at_capacity.set_u32(TEST_CLAIM0, 1);
    let mut full_log = Vec::with_capacity(512);
    for index in 0..14u8 {
        let payload: &[u8] = if index == 13 { &[0x5a; 8] } else { &[] };
        full_log.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        full_log.extend_from_slice(h(index).as_bytes());
        full_log.extend_from_slice(payload);
    }
    assert_eq!(full_log.len(), 512);
    at_capacity.set_bytes(512, &full_log);
    at_capacity.set_u64(TEST_USED0, 512);
    let attached = DiskBackend::attach(at_capacity.clone(), 0).unwrap();
    assert_eq!(attached.get(&h(13)).unwrap().unwrap(), &[0x5a; 8]);
    assert_eq!(at_capacity.writes.get(), 0);
}
