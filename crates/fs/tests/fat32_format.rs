//! FS-FAT host: explicit FAT32 options + LFN readdir.

use std::io::{Cursor, Read, Write};

const DISK_BYTES: usize = 64 * 1024 * 1024;

#[test]
fn format_64mib_with_explicit_options_is_fat32_and_lists_lfn() {
    let mut buf = vec![0u8; DISK_BYTES];
    {
        let mut cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
        let opts = fatfs::FormatVolumeOptions::new()
            .fat_type(fatfs::FatType::Fat32)
            .bytes_per_cluster(512);
        fatfs::format_volume(&mut cur, opts).expect("format");
    }
    let cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
    let fs = fatfs::FileSystem::new(cur, fatfs::FsOptions::new()).expect("mount");
    assert_eq!(fs.fat_type(), fatfs::FatType::Fat32);
    {
        let root = fs.root_dir();
        root.create_file("README.TXT")
            .unwrap()
            .write_all(b"hello\n")
            .unwrap();
        root.create_file("LONGNAME.TXT")
            .unwrap()
            .write_all(b"lfn\n")
            .unwrap();
        let mut names = Vec::new();
        for e in root.iter() {
            names.push(e.unwrap().file_name());
        }
        assert!(names.iter().any(|n| n == "README.TXT"), "{:?}", names);
        assert!(names.iter().any(|n| n == "LONGNAME.TXT"), "{:?}", names);
    }
}

#[test]
fn remount_sees_nested_bin_file() {
    let mut buf = vec![0u8; DISK_BYTES];
    {
        let mut cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
        let opts = fatfs::FormatVolumeOptions::new()
            .fat_type(fatfs::FatType::Fat32)
            .bytes_per_cluster(512);
        fatfs::format_volume(&mut cur, opts).expect("format");
    }
    {
        let cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
        let fs = fatfs::FileSystem::new(cur, fatfs::FsOptions::new()).expect("mount");
        fs.root_dir().create_dir("bin").unwrap();
        fs.root_dir()
            .create_file("bin/echo")
            .unwrap()
            .write_all(b"ELF")
            .unwrap();
        fs.unmount().unwrap();
    }
    let cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
    let fs = fatfs::FileSystem::new(cur, fatfs::FsOptions::new()).expect("remount");
    let mut f = fs.root_dir().open_file("bin/echo").unwrap();
    let mut out = Vec::new();
    f.read_to_end(&mut out).unwrap();
    assert_eq!(&out, b"ELF");
}

#[test]
fn remount_sees_written_file() {
    let mut buf = vec![0u8; DISK_BYTES];
    {
        let mut cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
        let opts = fatfs::FormatVolumeOptions::new()
            .fat_type(fatfs::FatType::Fat32)
            .bytes_per_cluster(512);
        fatfs::format_volume(&mut cur, opts).expect("format");
    }
    {
        let cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
        let fs = fatfs::FileSystem::new(cur, fatfs::FsOptions::new()).expect("mount");
        fs.root_dir()
            .create_file("x")
            .unwrap()
            .write_all(b"guest")
            .unwrap();
        fs.unmount().unwrap();
    }
    let cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
    let fs = fatfs::FileSystem::new(cur, fatfs::FsOptions::new()).expect("remount");
    let mut f = fs.root_dir().open_file("x").unwrap();
    let mut out = Vec::new();
    f.read_to_end(&mut out).unwrap();
    assert_eq!(&out, b"guest");
}

#[test]
fn blkstorage_cache_lists_readme() {
    use fs::fs_impls::fatfs::{BlkIoError, BlkStorage, FatFs};
    use fs::vfs::{FileSystem, NodeKind};

    let mut buf = vec![0u8; DISK_BYTES];
    {
        let mut cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
        let opts = fatfs::FormatVolumeOptions::new()
            .fat_type(fatfs::FatType::Fat32)
            .bytes_per_cluster(512);
        fatfs::format_volume(&mut cur, opts).expect("format");
    }
    {
        let cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
        let fs = fatfs::FileSystem::new(cur, fatfs::FsOptions::new()).expect("seed");
        fs.root_dir()
            .create_file("README.TXT")
            .unwrap()
            .write_all(b"ScriptOS /mnt/disk FAT32 sample\n")
            .unwrap();
        fs.root_dir().create_dir("SUB").unwrap();
        for name in ["SUB/A.TXT", "SUB/B.TXT", "SUB/C.TXT"] {
            fs.root_dir().create_file(name).unwrap();
        }
        fs.unmount().unwrap();
    }

    struct Disk(std::cell::RefCell<Vec<u8>>);
    static mut D: *const Disk = core::ptr::null();
    fn r512(lba: u64, out: &mut [u8]) -> Result<(), BlkIoError> {
        let d = unsafe { &*D };
        let off = (lba as usize) * 512;
        out.copy_from_slice(&d.0.borrow()[off..off + 512]);
        Ok(())
    }
    fn w512(lba: u64, inp: &[u8]) -> Result<(), BlkIoError> {
        let d = unsafe { &*D };
        let off = (lba as usize) * 512;
        d.0.borrow_mut()[off..off + 512].copy_from_slice(inp);
        Ok(())
    }
    let disk = Disk(std::cell::RefCell::new(buf));
    unsafe { D = &disk };
    let storage = BlkStorage::new((DISK_BYTES / 512) as u64, 0, r512, Some(w512));
    let fs = FatFs::mount(storage).expect("mount");
    let root = fs.root_inode();
    let names = root.readdir_at(0).unwrap();
    assert!(
        names
            .iter()
            .any(|(n, k)| n == "README.TXT" && *k == NodeKind::File),
        "{:?}",
        names
    );
    assert!(names.iter().any(|(n, k)| n == "SUB" && *k == NodeKind::Dir));
    let subdir = root.lookup("SUB").unwrap();
    let subnames = subdir.readdir_at(0).unwrap();
    assert_eq!(subnames.len(), 3);
    for name in ["A.TXT", "B.TXT", "C.TXT"] {
        assert!(subnames
            .iter()
            .any(|(n, k)| n == name && *k == NodeKind::File));
    }
    for (dir, full) in [(&root, &names), (&subdir, &subnames)] {
        assert!(!full.iter().any(|(name, _)| name == "." || name == ".."));
        for offset in [
            0,
            1,
            2,
            full.len() as u64 - 1,
            full.len() as u64,
            full.len() as u64 + 1,
            u64::MAX,
        ] {
            let expected = if offset < full.len() as u64 {
                &full[offset as usize..]
            } else {
                &[]
            };
            assert_eq!(
                dir.readdir_at(offset).unwrap().as_slice(),
                expected,
                "offset={offset}"
            );
        }
    }
    let f = root.lookup("README.TXT").unwrap();
    let mut out = [0u8; 32];
    let n = f.read_at(0, &mut out).unwrap();
    assert_eq!(&out[..n], b"ScriptOS /mnt/disk FAT32 sample\n");
    assert_eq!(f.read_at(9, &mut out[..9]).unwrap(), 9);
    assert_eq!(&out[..9], b"/mnt/disk");
    assert_eq!(f.read_at((n - 2) as u64, &mut out).unwrap(), 2);
    assert_eq!(&out[..2], b"e\n");
    for offset in [n as u64, u64::from(u32::MAX)] {
        assert_eq!(f.read_at(offset, &mut out).unwrap(), 0);
    }
}

#[test]
fn bare_format_options_are_not_fat32_on_64mib() {
    let mut buf = vec![0u8; DISK_BYTES];
    let mut cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
    fatfs::format_volume(&mut cur, fatfs::FormatVolumeOptions::new()).expect("format");
    let cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
    let fs = fatfs::FileSystem::new(cur, fatfs::FsOptions::new()).expect("mount");
    assert_ne!(
        fs.fat_type(),
        fatfs::FatType::Fat32,
        "bare FormatVolumeOptions must stay FAT16 — documents why fatimg forces Fat32"
    );
}

#[test]
fn dotfile_history_roundtrips_and_truncates_on_fat32() {
    use fs::fs_impls::fatfs::{BlkIoError, BlkStorage, FatFs};
    use fs::vfs::{FileSystem, NodeKind};

    let mut buf = vec![0u8; DISK_BYTES];
    {
        let mut cur = fatfs::StdIoWrapper::new(Cursor::new(&mut buf[..]));
        let opts = fatfs::FormatVolumeOptions::new()
            .fat_type(fatfs::FatType::Fat32)
            .bytes_per_cluster(512);
        fatfs::format_volume(&mut cur, opts).expect("format");
    }

    struct Disk(std::cell::RefCell<Vec<u8>>);
    static mut HIST_DISK: *const Disk = core::ptr::null();
    fn r512(lba: u64, out: &mut [u8]) -> Result<(), BlkIoError> {
        let d = unsafe { &*HIST_DISK };
        let off = (lba as usize) * 512;
        out.copy_from_slice(&d.0.borrow()[off..off + 512]);
        Ok(())
    }
    fn w512(lba: u64, inp: &[u8]) -> Result<(), BlkIoError> {
        let d = unsafe { &*HIST_DISK };
        let off = (lba as usize) * 512;
        d.0.borrow_mut()[off..off + 512].copy_from_slice(inp);
        Ok(())
    }

    let disk = Disk(std::cell::RefCell::new(buf));
    unsafe { HIST_DISK = &disk };

    // Boot 1: create `/mnt/disk/.history` and write command lines.
    {
        let storage = BlkStorage::new((DISK_BYTES / 512) as u64, 0, r512, Some(w512));
        let fs = FatFs::mount(storage).expect("mount 1");
        let root = fs.root_inode();
        let hist = root.create(".history", NodeKind::File).expect("create .history");
        let payload = b"echo hist-persist-marker\nhistory -w\n";
        assert_eq!(hist.write_at(0, payload).unwrap(), payload.len());
    }

    // Boot 2: remount and verify `.history` survived cold reboot, then truncate (history -c).
    {
        let storage = BlkStorage::new((DISK_BYTES / 512) as u64, 0, r512, Some(w512));
        let fs = FatFs::mount(storage).expect("mount 2");
        let root = fs.root_inode();
        let hist = root.lookup(".history").expect("lookup .history");
        let mut out = [0u8; 64];
        let n = hist.read_at(0, &mut out).unwrap();
        assert_eq!(&out[..n], b"echo hist-persist-marker\nhistory -w\n");
        hist.resize(0).unwrap();
    }

    // Boot 3: remount and confirm `.history` is empty after truncate.
    {
        let storage = BlkStorage::new((DISK_BYTES / 512) as u64, 0, r512, Some(w512));
        let fs = FatFs::mount(storage).expect("mount 3");
        let root = fs.root_inode();
        let hist = root.lookup(".history").expect("lookup .history");
        let mut out = [0u8; 16];
        assert_eq!(hist.read_at(0, &mut out).unwrap(), 0);
    }
}
