//! FAT32 adapter over `rust-fatfs` (`rafalh/rust-fatfs` @ c4b88477) implementing the
//! decoupled 5-object VFS `FileSystem` (`SuperBlock` + `StatFs`) and `Inode` traits.
//!
//! Guest (`feature = "disk"`): `alloc` + `lfn` only. Host `fatimg` adds `std`.

#[cfg(feature = "disk")]
mod live {
    use alloc::rc::Rc;
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::any::Any;
    use core::cell::RefCell;

    use fatfs::{IoBase, Read, Seek, SeekFrom, Write};

    use crate::vfs::{
        validate_component, DirEntry, FileSystem, FsFlags, Inode, InodeRef, NodeKind, NodeMeta,
        StatFs, VfsError,
    };

    /// Sector I/O error.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum BlkIoError {
        ReadOnly,
        Io,
    }

    impl fatfs::IoError for BlkIoError {
        fn is_interrupted(&self) -> bool {
            false
        }
        fn new_unexpected_eof_error() -> Self {
            Self::Io
        }
        fn new_write_zero_error() -> Self {
            Self::Io
        }
    }

    // Keep tiny: FatFs::mount moves this struct through the 64 KiB VU stack.
    const SEC_CACHE: usize = 8;

    /// `rust-fatfs` storage: cursor + 512B sector callbacks (guest = blk `disk_id=1`).
    /// `write512 = None` keeps the volume read-only.
    /// `base_lba` skips an MBR when present.
    pub struct BlkStorage {
        pub cursor: u64,
        pub nsectors: u64,
        pub base_lba: u64,
        pub read512: fn(u64, &mut [u8]) -> Result<(), BlkIoError>,
        pub write512: Option<fn(u64, &[u8]) -> Result<(), BlkIoError>>,
        cache_lba: [u64; SEC_CACHE],
        cache_sec: [[u8; 512]; SEC_CACHE],
        cache_used: usize,
    }

    impl BlkStorage {
        pub fn new(
            nsectors: u64,
            base_lba: u64,
            read512: fn(u64, &mut [u8]) -> Result<(), BlkIoError>,
            write512: Option<fn(u64, &[u8]) -> Result<(), BlkIoError>>,
        ) -> Self {
            BlkStorage {
                cursor: 0,
                nsectors,
                base_lba,
                read512,
                write512,
                cache_lba: [u64::MAX; SEC_CACHE],
                cache_sec: [[0u8; 512]; SEC_CACHE],
                cache_used: 0,
            }
        }

        fn cache_get(&self, lba: u64, out: &mut [u8; 512]) -> bool {
            let mut i = 0;
            while i < self.cache_used {
                if self.cache_lba[i] == lba {
                    out.copy_from_slice(&self.cache_sec[i]);
                    return true;
                }
                i += 1;
            }
            false
        }

        fn cache_put(&mut self, lba: u64, sec: &[u8; 512]) {
            let mut i = 0;
            while i < self.cache_used {
                if self.cache_lba[i] == lba {
                    self.cache_sec[i].copy_from_slice(sec);
                    return;
                }
                i += 1;
            }
            if self.cache_used < SEC_CACHE {
                let i = self.cache_used;
                self.cache_lba[i] = lba;
                self.cache_sec[i].copy_from_slice(sec);
                self.cache_used += 1;
            } else {
                self.cache_lba[0] = lba;
                self.cache_sec[0].copy_from_slice(sec);
            }
        }

        fn load512(&mut self, lba: u64, sec: &mut [u8; 512]) -> Result<(), BlkIoError> {
            if self.cache_get(lba, sec) {
                return Ok(());
            }
            (self.read512)(lba, sec)?;
            self.cache_put(lba, sec);
            Ok(())
        }

        fn store512(&mut self, lba: u64, sec: &[u8; 512]) -> Result<(), BlkIoError> {
            let write512 = match self.write512 {
                Some(f) => f,
                None => return Err(BlkIoError::ReadOnly),
            };
            write512(lba, sec)?;
            self.cache_put(lba, sec);
            Ok(())
        }
    }

    /// LBA of the first FAT volume. `0` = superfloppy (boot sector at LBA 0).
    pub fn fat_volume_lba(sec0: &[u8; 512]) -> u64 {
        let fat_jmp = sec0[0] == 0xEB || sec0[0] == 0xE9;
        let named = &sec0[0x36..0x39] == b"FAT" || &sec0[0x52..0x55] == b"FAT";
        if fat_jmp && named {
            return 0;
        }
        if sec0[510] != 0x55 || sec0[511] != 0xAA {
            return 0;
        }
        let mut i = 0;
        while i < 4 {
            let off = 0x1BE + i * 16;
            let ty = sec0[off + 4];
            if matches!(ty, 0x01 | 0x04 | 0x06 | 0x0B | 0x0C | 0x0E) {
                return u32::from_le_bytes([
                    sec0[off + 8],
                    sec0[off + 9],
                    sec0[off + 10],
                    sec0[off + 11],
                ]) as u64;
            }
            i += 1;
        }
        0
    }

    impl IoBase for BlkStorage {
        type Error = BlkIoError;
    }

    impl Read for BlkStorage {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, BlkIoError> {
            if buf.is_empty() {
                return Ok(0);
            }
            let cap = self.nsectors.saturating_mul(512);
            if self.cursor >= cap {
                return Ok(0);
            }
            let want = buf.len().min((cap - self.cursor) as usize);
            let mut done = 0;
            while done < want {
                let lba = self.cursor / 512 + self.base_lba;
                let off = (self.cursor % 512) as usize;
                let mut sec = [0u8; 512];
                self.load512(lba, &mut sec)?;
                let n = (512 - off).min(want - done);
                buf[done..done + n].copy_from_slice(&sec[off..off + n]);
                self.cursor += n as u64;
                done += n;
            }
            Ok(done)
        }
    }

    impl Write for BlkStorage {
        fn write(&mut self, buf: &[u8]) -> Result<usize, BlkIoError> {
            if self.write512.is_none() {
                return Err(BlkIoError::ReadOnly);
            }
            if buf.is_empty() {
                return Ok(0);
            }
            let cap = self.nsectors.saturating_mul(512);
            if self.cursor >= cap {
                return Ok(0);
            }
            let want = buf.len().min((cap - self.cursor) as usize);
            let mut done = 0;
            while done < want {
                let lba = self.cursor / 512 + self.base_lba;
                let off = (self.cursor % 512) as usize;
                let n = (512 - off).min(want - done);
                let mut sec = [0u8; 512];
                if off == 0 && n == 512 {
                    sec.copy_from_slice(&buf[done..done + 512]);
                } else {
                    self.load512(lba, &mut sec)?;
                    sec[off..off + n].copy_from_slice(&buf[done..done + n]);
                }
                self.store512(lba, &sec)?;
                self.cursor += n as u64;
                done += n;
            }
            Ok(done)
        }
        fn flush(&mut self) -> Result<(), BlkIoError> {
            Ok(())
        }
    }

    impl Seek for BlkStorage {
        fn seek(&mut self, pos: SeekFrom) -> Result<u64, BlkIoError> {
            let cap = self.nsectors.saturating_mul(512) as i128;
            let cur = self.cursor as i128;
            let next = match pos {
                SeekFrom::Start(n) => n as i128,
                SeekFrom::Current(d) => cur.saturating_add(d as i128),
                SeekFrom::End(d) => cap.saturating_add(d as i128),
            };
            if next < 0 || next > cap {
                return Err(BlkIoError::Io);
            }
            self.cursor = next as u64;
            Ok(self.cursor)
        }
    }

    type FatInner = fatfs::FileSystem<BlkStorage>;

    /// Mounted FAT16/FAT32 volume (`SuperBlock`).
    #[derive(Clone)]
    pub struct FatFs {
        inner: Rc<RefCell<FatInner>>,
        writable: bool,
        total_sectors: u64,
    }

    impl FatFs {
        pub fn mount(storage: BlkStorage) -> Result<Self, VfsError> {
            let writable = storage.write512.is_some();
            let total_sectors = storage.nsectors;
            let fs = FatInner::new(storage, fatfs::FsOptions::new()).map_err(map_fat)?;
            match fs.fat_type() {
                fatfs::FatType::Fat12 => return Err(VfsError::Backend),
                fatfs::FatType::Fat16 | fatfs::FatType::Fat32 => {}
            }
            Ok(FatFs {
                inner: Rc::new(RefCell::new(fs)),
                writable,
                total_sectors,
            })
        }
    }

    impl FileSystem for FatFs {
        fn fs_type(&self) -> &'static str {
            "fat32"
        }

        fn flags(&self) -> FsFlags {
            if self.writable {
                FsFlags::empty()
            } else {
                FsFlags::RDONLY
            }
        }

        fn root_inode(&self) -> InodeRef {
            Rc::new(FatInode {
                fs: self.inner.clone(),
                rel: String::from("/"),
                is_dir: true,
                ino: 1,
            })
        }

        fn statfs(&self) -> Result<StatFs, VfsError> {
            let fs = self.inner.borrow();
            // Note: Avoid scanning the entire 64 MiB FAT table on every `df` call in QEMU
            // unless cheap; `cluster_size` + `total_clusters` or `stats()` gives exact cluster geometry.
            // `fs.stats()` scans FAT once on FAT16/FAT32; on 64 MiB w/ 512B clusters that's 512 KB FAT.
            // Use `total_sectors` for O(1) deterministic volume capacity without 1,000 sector reads!
            let bsize = fs.cluster_size().max(512);
            let total_bytes = self.total_sectors.saturating_mul(512);
            let blocks = total_bytes / u64::from(bsize);
            Ok(StatFs {
                fs_type: "fat32",
                bsize,
                blocks,
                bfree: 0,
                bavail: 0,
                files: 0,
                ffree: 0,
                flags: self.flags(),
                namelen: 255,
            })
        }
    }

    struct FatInode {
        fs: Rc<RefCell<FatInner>>,
        rel: String,
        is_dir: bool,
        ino: u64,
    }

    fn ino_of(rel: &str) -> u64 {
        if rel == "/" {
            return 1;
        }
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in rel.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        if h <= 1 {
            2
        } else {
            h
        }
    }

    fn join_rel(parent: &str, name: &str) -> String {
        if parent == "/" {
            alloc::format!("/{name}")
        } else {
            alloc::format!("{parent}/{name}")
        }
    }

    fn fat_path(rel: &str) -> &str {
        if rel == "/" {
            ""
        } else {
            &rel[1..]
        }
    }

    fn map_fat(e: fatfs::Error<BlkIoError>) -> VfsError {
        match e {
            fatfs::Error::NotFound => VfsError::NotFound,
            fatfs::Error::AlreadyExists => VfsError::AlreadyExists,
            fatfs::Error::InvalidInput => VfsError::BadPath,
            fatfs::Error::Io(BlkIoError::ReadOnly) => VfsError::ReadOnly,
            fatfs::Error::Io(_) => VfsError::Backend,
            fatfs::Error::CorruptedFileSystem => VfsError::Backend,
            fatfs::Error::NotEnoughSpace => VfsError::NoSpace,
            fatfs::Error::DirectoryIsNotEmpty => VfsError::NotEmpty,
            fatfs::Error::InvalidFileNameLength => VfsError::NameTooLong,
            fatfs::Error::UnsupportedFileNameCharacter => VfsError::BadPath,
            _ => VfsError::Backend,
        }
    }

    impl FatInode {
        fn live_size(&self) -> Result<u64, VfsError> {
            if self.is_dir {
                return Ok(0);
            }
            let fs = self.fs.borrow();
            let mut file = fs
                .root_dir()
                .open_file(fat_path(&self.rel))
                .map_err(map_fat)?;
            Seek::seek(&mut file, SeekFrom::End(0)).map_err(map_fat)
        }
    }

    impl Inode for FatInode {
        fn as_any(&self) -> &dyn Any {
            self
        }

        fn metadata(&self) -> Result<NodeMeta, VfsError> {
            let size = self.live_size()?;
            Ok(NodeMeta {
                kind: if self.is_dir {
                    NodeKind::Dir
                } else {
                    NodeKind::File
                },
                size,
                mtime: 0,
                ino: self.ino,
            })
        }

        fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
            if !self.is_dir {
                return Err(VfsError::NotADirectory);
            }
            validate_component(name)?;
            let fs = self.fs.borrow();
            let dir = if self.rel == "/" {
                fs.root_dir()
            } else {
                fs.root_dir()
                    .open_dir(fat_path(&self.rel))
                    .map_err(map_fat)?
            };
            for ent in dir.iter() {
                let e = ent.map_err(map_fat)?;
                if e.file_name() == name {
                    let rel = join_rel(&self.rel, name);
                    return Ok(Rc::new(FatInode {
                        fs: self.fs.clone(),
                        is_dir: e.is_dir(),
                        ino: ino_of(&rel),
                        rel,
                    }));
                }
            }
            Err(VfsError::NotFound)
        }

        fn create(&self, name: &str, kind: NodeKind, _mtime: u64) -> Result<InodeRef, VfsError> {
            if !self.is_dir {
                return Err(VfsError::NotADirectory);
            }
            validate_component(name)?;
            if self.lookup(name).is_ok() {
                return Err(VfsError::AlreadyExists);
            }
            let fs = self.fs.borrow();
            let dir = if self.rel == "/" {
                fs.root_dir()
            } else {
                fs.root_dir()
                    .open_dir(fat_path(&self.rel))
                    .map_err(map_fat)?
            };
            match kind {
                NodeKind::File => {
                    let mut f = dir.create_file(name).map_err(map_fat)?;
                    Write::flush(&mut f).map_err(map_fat)?;
                }
                NodeKind::Dir => {
                    let _ = dir.create_dir(name).map_err(map_fat)?;
                }
            }
            let rel = join_rel(&self.rel, name);
            Ok(Rc::new(FatInode {
                fs: self.fs.clone(),
                is_dir: kind == NodeKind::Dir,
                ino: ino_of(&rel),
                rel,
            }))
        }

        fn unlink(&self, name: &str, _mtime: u64) -> Result<(), VfsError> {
            if !self.is_dir {
                return Err(VfsError::NotADirectory);
            }
            validate_component(name)?;
            let child = self.lookup(name)?;
            if child.kind() == NodeKind::Dir {
                return Err(VfsError::IsADirectory);
            }
            let fs = self.fs.borrow();
            let dir = if self.rel == "/" {
                fs.root_dir()
            } else {
                fs.root_dir()
                    .open_dir(fat_path(&self.rel))
                    .map_err(map_fat)?
            };
            dir.remove(name).map_err(map_fat)
        }

        fn rmdir(&self, name: &str, _mtime: u64) -> Result<(), VfsError> {
            if !self.is_dir {
                return Err(VfsError::NotADirectory);
            }
            validate_component(name)?;
            let child = self.lookup(name)?;
            if child.kind() != NodeKind::Dir {
                return Err(VfsError::NotADirectory);
            }
            let fs = self.fs.borrow();
            let dir = if self.rel == "/" {
                fs.root_dir()
            } else {
                fs.root_dir()
                    .open_dir(fat_path(&self.rel))
                    .map_err(map_fat)?
            };
            dir.remove(name).map_err(map_fat)
        }

        fn rename(
            &self,
            old_name: &str,
            new_dir: &dyn Inode,
            new_name: &str,
            _mtime: u64,
        ) -> Result<(), VfsError> {
            if !self.is_dir {
                return Err(VfsError::NotADirectory);
            }
            validate_component(old_name)?;
            validate_component(new_name)?;
            let dst = new_dir
                .as_any()
                .downcast_ref::<FatInode>()
                .ok_or(VfsError::CrossDevice)?;
            if !Rc::ptr_eq(&self.fs, &dst.fs) {
                return Err(VfsError::CrossDevice);
            }
            if !dst.is_dir {
                return Err(VfsError::NotADirectory);
            }
            let src_child = self.lookup(old_name)?;
            if self.rel == dst.rel && old_name == new_name {
                return Ok(());
            }
            if let Ok(existing) = dst.lookup(new_name) {
                match (src_child.kind(), existing.kind()) {
                    (NodeKind::Dir, NodeKind::File) => return Err(VfsError::NotADirectory),
                    (NodeKind::File, NodeKind::Dir) => return Err(VfsError::IsADirectory),
                    (NodeKind::Dir, NodeKind::Dir) => dst.rmdir(new_name, 0)?,
                    (NodeKind::File, NodeKind::File) => dst.unlink(new_name, 0)?,
                }
            }
            let fs = self.fs.borrow();
            let src_fat_dir = if self.rel == "/" {
                fs.root_dir()
            } else {
                fs.root_dir()
                    .open_dir(fat_path(&self.rel))
                    .map_err(map_fat)?
            };
            let dst_fat_dir = if dst.rel == "/" {
                fs.root_dir()
            } else {
                fs.root_dir()
                    .open_dir(fat_path(&dst.rel))
                    .map_err(map_fat)?
            };
            src_fat_dir
                .rename(old_name, &dst_fat_dir, new_name)
                .map_err(map_fat)
        }

        fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
            if !self.is_dir {
                return Err(VfsError::NotADirectory);
            }
            let fs = self.fs.borrow();
            let dir = if self.rel == "/" {
                fs.root_dir()
            } else {
                fs.root_dir()
                    .open_dir(fat_path(&self.rel))
                    .map_err(map_fat)?
            };
            let mut skip = offset;
            let mut out = Vec::new();
            for ent in dir.iter() {
                let e = ent.map_err(map_fat)?;
                let name = e.file_name();
                if name == "." || name == ".." {
                    continue;
                }
                if skip != 0 {
                    skip -= 1;
                    continue;
                }
                let kind = if e.is_dir() {
                    NodeKind::Dir
                } else {
                    NodeKind::File
                };
                let rel = join_rel(&self.rel, &name);
                out.push(DirEntry::new(ino_of(&rel), name, kind));
            }
            Ok(out)
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
            if self.is_dir {
                return Err(VfsError::IsADirectory);
            }
            if buf.is_empty() {
                return Ok(0);
            }
            let fs = self.fs.borrow();
            let mut file = fs
                .root_dir()
                .open_file(fat_path(&self.rel))
                .map_err(map_fat)?;
            Seek::seek(&mut file, SeekFrom::Start(offset)).map_err(map_fat)?;
            let mut n = 0;
            while n < buf.len() {
                let r = Read::read(&mut file, &mut buf[n..]).map_err(map_fat)?;
                if r == 0 {
                    break;
                }
                n += r;
            }
            Ok(n)
        }

        fn write_at(&self, offset: u64, buf: &[u8], _mtime: u64) -> Result<usize, VfsError> {
            if self.is_dir {
                return Err(VfsError::IsADirectory);
            }
            let fs = self.fs.borrow();
            let mut file = fs
                .root_dir()
                .open_file(fat_path(&self.rel))
                .map_err(map_fat)?;
            let cur = Seek::seek(&mut file, SeekFrom::End(0)).map_err(map_fat)?;
            if offset > cur {
                let zeros = [0u8; 512];
                let mut left = offset - cur;
                while left > 0 {
                    let n = left.min(512) as usize;
                    let w = Write::write(&mut file, &zeros[..n]).map_err(map_fat)?;
                    if w == 0 {
                        return Err(VfsError::NoSpace);
                    }
                    left -= w as u64;
                }
            } else {
                Seek::seek(&mut file, SeekFrom::Start(offset)).map_err(map_fat)?;
            }
            let mut n = 0;
            while n < buf.len() {
                let w = Write::write(&mut file, &buf[n..]).map_err(map_fat)?;
                if w == 0 {
                    break;
                }
                n += w;
            }
            Write::flush(&mut file).map_err(map_fat)?;
            Ok(n)
        }

        fn truncate(&self, new_size: u64, _mtime: u64) -> Result<(), VfsError> {
            if self.is_dir {
                return Err(VfsError::IsADirectory);
            }
            let fs = self.fs.borrow();
            let mut file = fs
                .root_dir()
                .open_file(fat_path(&self.rel))
                .map_err(map_fat)?;
            let cur = Seek::seek(&mut file, SeekFrom::End(0)).map_err(map_fat)?;
            if new_size < cur {
                Seek::seek(&mut file, SeekFrom::Start(new_size)).map_err(map_fat)?;
                file.truncate().map_err(map_fat)?;
            } else if new_size > cur {
                let zeros = [0u8; 512];
                let mut left = new_size - cur;
                while left > 0 {
                    let n = left.min(512) as usize;
                    let w = Write::write(&mut file, &zeros[..n]).map_err(map_fat)?;
                    if w == 0 {
                        return Err(VfsError::NoSpace);
                    }
                    left -= w as u64;
                }
            }
            Write::flush(&mut file).map_err(map_fat)?;
            Ok(())
        }
    }

    #[cfg(test)]
    mod storage_write_tests {
        use super::*;
        use alloc::vec::Vec;
        use core::cell::RefCell;

        struct Mem(RefCell<Vec<u8>>);
        static mut DISK: *const Mem = core::ptr::null();

        fn read512(lba: u64, buf: &mut [u8]) -> Result<(), BlkIoError> {
            let d = unsafe { &*DISK };
            let off = (lba as usize) * 512;
            let g = d.0.borrow();
            buf.copy_from_slice(&g[off..off + 512]);
            Ok(())
        }
        fn write512(lba: u64, buf: &[u8]) -> Result<(), BlkIoError> {
            let d = unsafe { &*DISK };
            let off = (lba as usize) * 512;
            d.0.borrow_mut()[off..off + 512].copy_from_slice(buf);
            Ok(())
        }

        #[test]
        fn blkstorage_write_roundtrip() {
            let n = 128 * 1024;
            let mem = Mem(RefCell::new(alloc::vec![0u8; n]));
            unsafe { DISK = &mem };
            let mut s = BlkStorage::new((n / 512) as u64, 0, read512, Some(write512));
            Write::write(&mut s, b"hello").unwrap();
            s.cursor = 0;
            let mut out = [0u8; 5];
            Read::read(&mut s, &mut out).unwrap();
            assert_eq!(&out, b"hello");
        }

        #[test]
        fn mbr_partition_lba_is_detected() {
            let mut sec = [0u8; 512];
            sec[510] = 0x55;
            sec[511] = 0xAA;
            sec[0x1BE + 4] = 0x0C;
            sec[0x1BE + 8] = 63;
            assert_eq!(fat_volume_lba(&sec), 63);
        }

        #[test]
        fn fat_boot_sector_is_superfloppy() {
            let mut sec = [0u8; 512];
            sec[0] = 0xEB;
            sec[0x36..0x39].copy_from_slice(b"FAT");
            sec[510] = 0x55;
            sec[511] = 0xAA;
            assert_eq!(fat_volume_lba(&sec), 0);
        }
    }
}

#[cfg(feature = "disk")]
pub use live::{fat_volume_lba, BlkIoError, BlkStorage, FatFs};
