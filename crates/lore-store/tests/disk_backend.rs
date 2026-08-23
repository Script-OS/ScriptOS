//! `DiskBackend` host 语义（去重 / 半区 claim / 重挂载可见）。
//! 当前仅 host-tested sector backend（MemSectors）；未来由正式
//! typed block data plane（DEV-1/STORE-1）接入。

use lore_store::backend::{DiskBackend, MemSectors, StoreBackend};
use lore_store::Hash;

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
