use fs::fs_impls::ramfs::RamFs;
use fs::fs_impls::fatfs::{BlkIoError, BlkStorage, FatFs};
use fs::vfs::{FileSystem, InodeRef, NodeKind};
use std::cell::RefCell;
use std::io::Cursor;

fn bytes(node: &InodeRef) -> String {
    let mut output = [0u8; 32];
    match node.read_at(0, &mut output) {
        Ok(n) => String::from_utf8_lossy(&output[..n]).into_owned(),
        Err(e) => format!("error:{e:?}"),
    }
}

fn record(id: &str, fields: &[(&str, String)]) {
    print!("{{\"id\":{id:?}");
    for (key, value) in fields { print!(",{key:?}:{value:?}"); }
    println!("}}");
}

fn ram_inode() {
    let fs = RamFs::new();
    let root = fs.root_inode();
    let old = root.create("old", NodeKind::File).unwrap();
    old.write_at(0, b"original").unwrap();
    let before = bytes(&old);
    root.unlink("old").unwrap();
    assert!(root.lookup("old").is_err());
    let after_unlink = bytes(&old);
    let replacement = root.create("new", NodeKind::File).unwrap();
    replacement.write_at(0, b"replacement").unwrap();
    let after_reuse = bytes(&old);
    let same_ino = old.ino() == replacement.ino();
    let old_write = format!("{:?}", old.write_at(0, b"old-writer"));
    record("ram_live_file", &[
        ("before", before), ("after_unlink", after_unlink),
        ("after_reuse", after_reuse), ("same_ino", same_ino.to_string()),
        ("old_write", old_write), ("replacement_after_old_write", bytes(&replacement)),
    ]);
    let neighbor = root.create("neighbor", NodeKind::File).unwrap();
    neighbor.write_at(0, b"neighbor").unwrap();
    root.unlink("new").unwrap();
    record("ram_neighbor_control", &[("bytes", bytes(&neighbor))]);

    let dir = root.create("dir", NodeKind::Dir).unwrap();
    let before_kind = format!("{:?}", dir.type_());
    root.unlink("dir").unwrap();
    let file = root.create("file", NodeKind::File).unwrap();
    record("ram_live_directory", &[
        ("before_kind", before_kind), ("after_kind", format!("{:?}", dir.type_())),
        ("same_ino", (dir.ino() == file.ino()).to_string()),
    ]);
}

fn offsets() {
    for offset in [1u64, 8193, u32::MAX as u64, 1u64 << 32, (1u64 << 32) + 1, u64::MAX] {
        let fs = RamFs::new();
        let file = fs.root_inode().create("file", NodeKind::File).unwrap();
        file.write_at(0, b"original").unwrap();
        let result = format!("{:?}", file.write_at(offset, b"X"));
        record(&format!("ram_offset_{offset}"), &[
            ("offset", offset.to_string()), ("result", result), ("bytes", bytes(&file)),
        ]);
    }
}

// The observer is single-threaded, matching the retained adapter's contract.
// A raw pointer avoids adding a synchronization contract to the product code.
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

fn fat_inode() {
    let mut volume = vec![0u8; 64 * 1024 * 1024];
    let mut io = fatfs::StdIoWrapper::new(Cursor::new(&mut volume[..]));
    fatfs::format_volume(&mut io, fatfs::FormatVolumeOptions::new()
        .fat_type(fatfs::FatType::Fat32).bytes_per_cluster(512)).unwrap();
    let disk = RefCell::new(volume);
    unsafe { DISK_PTR = &disk; }
    let fs = FatFs::mount(BlkStorage::new(64 * 1024 * 1024 / 512, 0, read512, Some(write512))).unwrap();
    let root = fs.root_inode();
    let old = root.create("same.txt", NodeKind::File).unwrap();
    old.write_at(0, b"original").unwrap();
    let before = bytes(&old);
    root.unlink("same.txt").unwrap();
    let after_unlink = bytes(&old);
    let replacement = root.create("same.txt", NodeKind::File).unwrap();
    replacement.write_at(0, b"replacement").unwrap();
    let after_reuse = bytes(&old);
    let old_write = format!("{:?}", old.write_at(0, b"old-writer"));
    record("fat_live_file", &[
        ("before", before), ("after_unlink", after_unlink), ("after_reuse", after_reuse),
        ("same_ino", (old.ino() == replacement.ino()).to_string()),
        ("old_write", old_write), ("replacement_after_old_write", bytes(&replacement)),
    ]);
    drop(root); drop(old); drop(replacement); drop(fs);
    unsafe { DISK_PTR = std::ptr::null(); }
}

fn main() { ram_inode(); offsets(); fat_inode(); }
