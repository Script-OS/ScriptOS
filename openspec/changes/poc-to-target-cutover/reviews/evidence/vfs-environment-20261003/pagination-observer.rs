use fs::fs_impls::fatfs::{BlkIoError, BlkStorage, FatFs};
use fs::vfs::{FileSystem, InodeRef, NodeKind};
use std::cell::RefCell;
use std::io::Cursor;

static mut DISK_PTR: *const RefCell<Vec<u8>> = std::ptr::null();
fn read512(lba: u64, out: &mut [u8]) -> Result<(), BlkIoError> {
    let disk = unsafe { &*DISK_PTR };
    let offset = usize::try_from(lba).unwrap().checked_mul(512).unwrap();
    out.copy_from_slice(&disk.borrow()[offset..offset + 512]);
    Ok(())
}
fn write512(lba: u64, data: &[u8]) -> Result<(), BlkIoError> {
    let disk = unsafe { &*DISK_PTR };
    let offset = usize::try_from(lba).unwrap().checked_mul(512).unwrap();
    disk.borrow_mut()[offset..offset + 512].copy_from_slice(data);
    Ok(())
}
fn listing(node: &InodeRef, offset: u64) -> String {
    let entries = node.readdir_at(offset).unwrap();
    entries.iter().map(|(name, kind)| format!("{name}:{kind:?}")).collect::<Vec<_>>().join(",")
}
fn main() {
    let mut volume = vec![0u8; 64 * 1024 * 1024];
    let mut io = fatfs::StdIoWrapper::new(Cursor::new(&mut volume[..]));
    fatfs::format_volume(&mut io, fatfs::FormatVolumeOptions::new()
        .fat_type(fatfs::FatType::Fat32).bytes_per_cluster(512)).unwrap();
    let disk = RefCell::new(volume);
    unsafe { DISK_PTR = &disk; }
    let fs = FatFs::mount(BlkStorage::new(64 * 1024 * 1024 / 512, 0, read512, Some(write512))).unwrap();
    let root = fs.root_inode();
    let sub = root.create("sub", NodeKind::Dir).unwrap();
    sub.create("a.txt", NodeKind::File).unwrap();
    sub.create("b.txt", NodeKind::File).unwrap();
    sub.create("c.txt", NodeKind::File).unwrap();
    drop(sub);
    let sub = root.lookup("sub").unwrap();
    for offset in 0..=4 {
        println!("offset={offset} {:?}", listing(&sub, offset));
    }
}
