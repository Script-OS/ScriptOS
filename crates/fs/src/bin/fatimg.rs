//! Host tool: format a ≥64MiB raw image as FAT32 + 512B clusters + LFN samples.
//!
//! Must pass `.fat_type(Fat32).bytes_per_cluster(512)`. Bare `FormatVolumeOptions::new()`
//! yields FAT16 on 64MiB (rust-fatfs `estimate_fat_type`).

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::ExitCode;

const DISK_BYTES: u64 = 64 * 1024 * 1024;
const README: &[u8] = b"ScriptOS /mnt/disk FAT32 sample\n";
const LONG: &[u8] = b"long file name ok\n";

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let first = match args.next() {
        Some(s) => s,
        None => "target/disk.img".into(),
    };
    let result = if first == "--cat" {
        let img = args.next().unwrap_or_else(|| "target/disk.img".into());
        let name = args.next().unwrap_or_else(|| "x".into());
        cat_file(&img, &name)
    } else if first == "--from-dir" {
        let dir = args.next().unwrap_or_else(|| "fat-test".into());
        let img = args.next().unwrap_or_else(|| "target/disk.img".into());
        format_from_dir(&img, &dir).map(|n| {
            println!("fatimg: {} FAT32 from {} ({} files)", img, dir, n);
        })
    } else {
        format_image(&first).map(|()| {
            println!("fatimg: {} FAT32 + LFN (README.TXT, LONGNAME.TXT)", first);
        })
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fatimg: {}", e);
            ExitCode::FAILURE
        }
    }
}

fn cat_file(img: &str, name: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(img)?;
    let fs = fatfs::FileSystem::new(&mut file, fatfs::FsOptions::new()).map_err(io_err)?;
    let mut f = fs.root_dir().open_file(name).map_err(io_err)?;
    let mut buf = Vec::new();
    io::Read::read_to_end(&mut f, &mut buf)?;
    io::stdout().write_all(&buf)?;
    Ok(())
}

fn format_image(path: &str) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.set_len(DISK_BYTES)?;
    format_and_seed(&mut file)
}

fn format_from_dir(img: &str, dir: &str) -> io::Result<usize> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(img)?;
    file.set_len(DISK_BYTES)?;
    let opts = fatfs::FormatVolumeOptions::new()
        .fat_type(fatfs::FatType::Fat32)
        .bytes_per_cluster(512);
    {
        let mut storage = fatfs::StdIoWrapper::new(&mut file);
        fatfs::format_volume(&mut storage, opts).map_err(io_err)?;
    }
    file.seek(SeekFrom::Start(0))?;
    let fs = fatfs::FileSystem::new(&mut file, fatfs::FsOptions::new()).map_err(io_err)?;
    if fs.fat_type() != fatfs::FatType::Fat32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("format produced {:?}, want Fat32", fs.fat_type()),
        ));
    }
    let mut n = 0usize;
    {
        let root = fs.root_dir();
        // Stack walk: hidden (`.` prefix) skipped. FAT rel uses `/`.
        let mut stack = vec![(Path::new(dir).to_path_buf(), String::new())];
        while let Some((host, fat_rel)) = stack.pop() {
            let mut ents: Vec<_> = fs::read_dir(&host)?.collect::<io::Result<Vec<_>>>()?;
            ents.sort_by_key(|e| e.file_name());
            for ent in ents {
                let path = ent.path();
                let name = match path.file_name().and_then(|s| s.to_str()) {
                    Some(s) if !s.starts_with('.') => s.to_string(),
                    _ => continue,
                };
                let fat_path = if fat_rel.is_empty() {
                    name.clone()
                } else {
                    format!("{}/{}", fat_rel, name)
                };
                let ft = ent.file_type()?;
                if ft.is_dir() {
                    root.create_dir(&fat_path).map_err(io_err)?;
                    stack.push((path, fat_path));
                } else if ft.is_file() {
                    let data = fs::read(&path)?;
                    let mut f = root.create_file(&fat_path).map_err(io_err)?;
                    f.write_all(&data)?;
                    n += 1;
                }
            }
        }
    }
    fs.unmount().map_err(io_err)?;
    Ok(n)
}

fn format_and_seed(file: &mut File) -> io::Result<()> {
    let opts = fatfs::FormatVolumeOptions::new()
        .fat_type(fatfs::FatType::Fat32)
        .bytes_per_cluster(512);
    let mut storage = fatfs::StdIoWrapper::new(&mut *file);
    fatfs::format_volume(&mut storage, opts).map_err(io_err)?;
    drop(storage);
    file.seek(SeekFrom::Start(0))?;
    let fs = fatfs::FileSystem::new(&mut *file, fatfs::FsOptions::new()).map_err(io_err)?;
    if fs.fat_type() != fatfs::FatType::Fat32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("format produced {:?}, want Fat32", fs.fat_type()),
        ));
    }
    {
        let root = fs.root_dir();
        let mut f = root.create_file("README.TXT").map_err(io_err)?;
        f.write_all(README)?;
        let mut g = root.create_file("LONGNAME.TXT").map_err(io_err)?;
        g.write_all(LONG)?;
    }
    fs.unmount().map_err(io_err)?;
    Ok(())
}

fn io_err<E: core::fmt::Display>(e: E) -> io::Error {
    io::Error::new(io::ErrorKind::Other, e.to_string())
}
