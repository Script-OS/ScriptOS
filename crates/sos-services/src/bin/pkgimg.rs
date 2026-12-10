//! 打包或检查 QEMU 只读包镜像。清单相对路径以清单文件所在目录为准。

use sos_services::package_image::{
    build::{build, CAP_NAMES},
    Carrier, Catalog, CAPACITY,
};
use sos_services::{
    bin_protocol::{BIN_APPS, IMAGE_CAP},
    system_image,
};
use std::{
    env, fs,
    io::{self, Read},
    path::Path,
    process::ExitCode,
};

fn load(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(CAPACITY as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > CAPACITY {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "exceeds shared cache slot",
        ));
    }
    Ok(bytes)
}

fn list(items: impl Iterator<Item = String>) -> String {
    let names = items.collect::<Vec<_>>();
    if names.is_empty() {
        "-".into()
    } else {
        names.join(",")
    }
}

fn keys(keys: &[u32]) -> String {
    list(keys.iter().map(|k| {
        String::from_utf8_lossy(&k.to_le_bytes())
            .trim_end()
            .to_owned()
    }))
}

fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|n| format!("{n:02x}")).collect()
}

fn inspect(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = load(Path::new(path))?;
    let catalog = Catalog::parse(&bytes)
        .filter(|c| c.verify())
        .ok_or("invalid package image")?;
    for i in 0..catalog.len() {
        let p = catalog.get(i).unwrap();
        let kind = match p.carrier {
            Carrier::Elf => "elf",
            Carrier::Wasm => "wasm",
        };
        let caps = list(
            CAP_NAMES
                .iter()
                .filter(|(_, bit)| p.caps & bit != 0)
                .map(|(s, _)| s.to_string()),
        );
        println!(
            "source={} name={} version={} carrier={} tenants=0x{:08x} provides={} deps={} caps={} digest={} revision={} offset={} len={} boot={}",
            p.source,
            p.name,
            p.version,
            kind,
            p.tenant_mask,
            keys(&p.p_keys[..p.p_count]),
            keys(&p.d_keys[..p.d_count]),
            caps,
            hex(&p.digest),
            hex(&p.revision),
            p.image.as_ptr() as usize - bytes.as_ptr() as usize,
            p.image.len(),
            if catalog.initial_selection().contains_slot(i) {
                "yes"
            } else {
                "no"
            }
        );
    }
    Ok(())
}

fn build_system(dir: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; system_image::DIRECTORY_LEN];
    for (index, app) in BIN_APPS.iter().enumerate() {
        let path = dir.join(app.name);
        let start = bytes.len();
        fs::File::open(&path)
            .and_then(|file| file.take(IMAGE_CAP as u64 + 1).read_to_end(&mut bytes))
            .map_err(|err| io::Error::new(err.kind(), format!("{}: {err}", path.display())))?;
        if !(1..=IMAGE_CAP).contains(&(bytes.len() - start)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: expected 1..={IMAGE_CAP} bytes", path.display()),
            ));
        }
        if bytes.len() > system_image::CAPACITY {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "system commands exceed shared cache slot",
            ));
        }
        let end = (bytes.len() - system_image::DIRECTORY_LEN) as u32;
        bytes[index * 4..index * 4 + 4].copy_from_slice(&end.to_le_bytes());
    }
    Ok(bytes)
}

fn execute() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [flag, file] if flag == "--inspect" => inspect(file),
        [flag, dir, output] if flag == "--system-bin" => {
            fs::write(output, build_system(Path::new(dir))?)?;
            Ok(())
        }
        [manifest, graph, output] => {
            let path = Path::new(manifest);
            let src = fs::read_to_string(path)?;
            let graph = fs::read(graph)?;
            let dir = path.parent().unwrap_or(Path::new("."));
            let image = build(&src, &graph, |file| load(&dir.join(file)))?;
            fs::write(output, image)?;
            Ok(())
        }
        _ => Err("usage: pkgimg MANIFEST GRAPH IMAGE | pkgimg --inspect IMAGE | pkgimg --system-bin DIR OUTPUT".into()),
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pkgimg: {e}");
            ExitCode::FAILURE
        }
    }
}
