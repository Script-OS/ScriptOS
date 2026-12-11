//! 打包或检查 QEMU 只读包镜像、系统工具镜像、系统服务 PIE 镜像与 4 KiB 预重定位引导根服务包。

use shared::boot_bundle::{
    BootBundleHeader, BootPageDesc, BootProcDesc, BOOT_BUNDLE_MAGIC, BOOT_MAX_PAGES,
};
use shared::{PAGE_PERM_RW, USER_STACK_TOP_VA};
use sos_services::elf::{ElfPlan, PAGE_SIZE, PIE_DEFAULT_BASE};
use sos_services::package_image::{
    build::{build, CAP_NAMES},
    Carrier, Catalog, CAPACITY,
};
use sos_services::{bin_protocol::BIN_APPS, service_image, system_image};
use std::{
    env, fs,
    io::{self, Read},
    path::Path,
    process::ExitCode,
};

const PM_BOOT_STACK_PAGES: usize = 16; // 64 KiB (0x402F_0000..0x4030_0000), Guard Page 0x402E_F000 unmapped
const MM_BOOT_STACK_PAGES: usize = 8; // 32 KiB (0x402F_8000..0x4030_0000), Guard Page 0x402E_F000 unmapped
const MEGAPAGE_PAGES: usize = 512; // First 2 MiB frame 0x8520_0000..0x8540_0000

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
        let cap = system_image::app_image_cap(app.name);
        let path = dir.join(app.name);
        let start = bytes.len();
        fs::File::open(&path)
            .and_then(|file| file.take(cap as u64 + 1).read_to_end(&mut bytes))
            .map_err(|err| io::Error::new(err.kind(), format!("{}: {err}", path.display())))?;
        if !(1..=cap).contains(&(bytes.len() - start)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: expected 1..={cap} bytes", path.display()),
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

fn build_services(dir: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; service_image::DIRECTORY_LEN];
    for (index, &name) in service_image::SERVICE_NAMES.iter().enumerate() {
        let cap = service_image::SERVICE_IMAGE_CAP;
        let path = dir.join(name);
        let start = bytes.len();
        fs::File::open(&path)
            .and_then(|file| file.take(cap as u64 + 1).read_to_end(&mut bytes))
            .map_err(|err| io::Error::new(err.kind(), format!("{}: {err}", path.display())))?;
        let slice = &bytes[start..];
        if !(1..=cap).contains(&slice.len()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: expected 1..={cap} bytes", path.display()),
            ));
        }
        let plan = ElfPlan::parse(slice, PIE_DEFAULT_BASE).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: W^X PIE ELF check failed ({e:?})", path.display()),
            )
        })?;
        if !plan.is_pie {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: expected ET_DYN PIE ELF", path.display()),
            ));
        }
        if bytes.len() > service_image::CAPACITY {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "system services exceed 6 MiB shared cache slot",
            ));
        }
        let end = (bytes.len() - service_image::DIRECTORY_LEN) as u32;
        bytes[index * 4..index * 4 + 4].copy_from_slice(&end.to_le_bytes());
    }
    Ok(bytes)
}

fn materialize_boot_proc(
    label: &str,
    elf_bytes: &[u8],
    stack_pages: usize,
    next_gpa_idx: &mut u32,
    bundle_pages: &mut Vec<u8>,
) -> io::Result<BootProcDesc> {
    if !(1..=service_image::SERVICE_IMAGE_CAP).contains(&elf_bytes.len()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label}: ELF size out of bounds"),
        ));
    }
    let plan = ElfPlan::parse(elf_bytes, PIE_DEFAULT_BASE).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label}: W^X PIE ELF parse failed ({e:?})"),
        )
    })?;
    if !plan.is_pie {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label}: expected ET_DYN PIE ELF"),
        ));
    }
    let total_proc_pages = plan.pages().len() + stack_pages;
    if total_proc_pages > BOOT_MAX_PAGES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{label}: requires {total_proc_pages} 4KiB pages > BOOT_MAX_PAGES({BOOT_MAX_PAGES})"
            ),
        ));
    }

    let mut desc = BootProcDesc {
        entry_va: plan.entry_va as u64,
        user_sp: USER_STACK_TOP_VA as u64,
        page_count: total_proc_pages as u32,
        _pad: 0,
        pages: [BootPageDesc::ZERO; BOOT_MAX_PAGES],
    };

    let mut page_buf = [0u8; PAGE_SIZE];
    let mut slot = 0usize;
    for spec in plan.pages() {
        plan.fill_page(elf_bytes, spec.va, &mut page_buf)
            .map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{label}: fill_page failed at {:#x} ({e:?})", spec.va),
                )
            })?;
        desc.pages[slot] = BootPageDesc {
            va: spec.va as u64,
            gpa_page_idx: *next_gpa_idx,
            perm: spec.perm as u32,
        };
        *next_gpa_idx += 1;
        bundle_pages.extend_from_slice(&page_buf);
        slot += 1;
    }

    page_buf.fill(0);
    let stack_base = USER_STACK_TOP_VA - stack_pages * PAGE_SIZE;
    for i in 0..stack_pages {
        let va = stack_base + i * PAGE_SIZE;
        desc.pages[slot] = BootPageDesc {
            va: va as u64,
            gpa_page_idx: *next_gpa_idx,
            perm: PAGE_PERM_RW as u32,
        };
        *next_gpa_idx += 1;
        bundle_pages.extend_from_slice(&page_buf);
        slot += 1;
    }

    Ok(desc)
}

fn build_boot_bundle(pm_elf: &[u8], mm_elf: &[u8]) -> io::Result<Vec<u8>> {
    // gpa_page_idx 0 = IDLE_CODE_GPA (0x8520_0000), gpa_page_idx 1 = BOOT_BUNDLE_GPA header (0x8520_1000)
    let mut next_gpa_idx: u32 = 2;
    let mut bundle = vec![0u8; PAGE_SIZE];
    let pm_desc = materialize_boot_proc(
        "service-pm",
        pm_elf,
        PM_BOOT_STACK_PAGES,
        &mut next_gpa_idx,
        &mut bundle,
    )?;
    let mm_desc = materialize_boot_proc(
        "service-mm",
        mm_elf,
        MM_BOOT_STACK_PAGES,
        &mut next_gpa_idx,
        &mut bundle,
    )?;
    if (next_gpa_idx as usize) > MEGAPAGE_PAGES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "boot-services.bin occupies {next_gpa_idx} pages, exceeding first 2 MiB frame ({MEGAPAGE_PAGES} pages)"
            ),
        ));
    }
    let header = BootBundleHeader {
        magic: BOOT_BUNDLE_MAGIC,
        total_boot_pages: next_gpa_idx,
        reserved0: 0,
        reserved1: [0; 2],
        pm: pm_desc,
        mm: mm_desc,
    };
    let hdr_bytes = unsafe {
        core::slice::from_raw_parts(
            (&raw const header) as *const u8,
            core::mem::size_of::<BootBundleHeader>(),
        )
    };
    bundle[..hdr_bytes.len()].copy_from_slice(hdr_bytes);
    Ok(bundle)
}

fn execute() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [flag, file] if flag == "--inspect" => inspect(file),
        [flag, dir, output] if flag == "--system-bin" => {
            fs::write(output, build_system(Path::new(dir))?)?;
            Ok(())
        }
        [flag, dir, output] if flag == "--system-services" => {
            fs::write(output, build_services(Path::new(dir))?)?;
            Ok(())
        }
        [flag, pm_path, mm_path, output] if flag == "--boot-bundle" => {
            let pm_elf = fs::read(pm_path)?;
            let mm_elf = fs::read(mm_path)?;
            fs::write(output, build_boot_bundle(&pm_elf, &mm_elf)?)?;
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
        _ => Err(
            "usage: pkgimg MANIFEST GRAPH IMAGE | pkgimg --inspect IMAGE | pkgimg --system-bin DIR OUTPUT | pkgimg --system-services DIR OUTPUT | pkgimg --boot-bundle PM_ELF MM_ELF OUTPUT"
                .into(),
        ),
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

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{PAGE_PERM_R, PAGE_PERM_RX, USER_STACK_GUARD_VA};
    use sos_services::bin_protocol::IMAGE_CAP;
    use sos_services::service_image::ServiceImage;
    use sos_services::system_image::{Image, SHELL_IMAGE_CAP};
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = env::temp_dir().join(format!(
                "sos_pkgimg_test_{tag}_{}_{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn seed_bins(dir: &Path) {
        for (i, app) in BIN_APPS.iter().enumerate() {
            fs::write(dir.join(app.name), [((i + 1) as u8); 16]).unwrap();
        }
    }

    fn synthetic_pie_elf(wx_bad: bool) -> Vec<u8> {
        let mut img = vec![0u8; 0x3000];
        // ELF64 LE ET_DYN(3) EM_RISCV(243)
        img[0..4].copy_from_slice(b"\x7fELF");
        img[4] = 2;
        img[5] = 1;
        img[6] = 1;
        img[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        img[18..20].copy_from_slice(&243u16.to_le_bytes()); // EM_RISCV
        img[20..24].copy_from_slice(&1u32.to_le_bytes());
        img[24..32].copy_from_slice(&0x1000u64.to_le_bytes()); // e_entry
        img[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
        img[52..54].copy_from_slice(&64u16.to_le_bytes());
        img[54..56].copy_from_slice(&56u16.to_le_bytes());
        img[56..58].copy_from_slice(&3u16.to_le_bytes());

        let write_phdr = |buf: &mut [u8], idx: usize, flags: u32, off: u64, vaddr: u64, fsz: u64, msz: u64| {
            let base = 64 + idx * 56;
            buf[base..base + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
            buf[base + 4..base + 8].copy_from_slice(&flags.to_le_bytes());
            buf[base + 8..base + 16].copy_from_slice(&off.to_le_bytes());
            buf[base + 16..base + 24].copy_from_slice(&vaddr.to_le_bytes());
            buf[base + 24..base + 32].copy_from_slice(&vaddr.to_le_bytes());
            buf[base + 32..base + 40].copy_from_slice(&fsz.to_le_bytes());
            buf[base + 40..base + 48].copy_from_slice(&msz.to_le_bytes());
            buf[base + 48..base + 56].copy_from_slice(&4096u64.to_le_bytes());
        };
        write_phdr(&mut img, 0, 4, 0x0, 0x0, 0x200, 0x200); // PF_R
        let code_flags = if wx_bad { 4 | 2 | 1 } else { 4 | 1 };
        write_phdr(&mut img, 1, code_flags, 0x1000, 0x1000, 8, 8); // PF_R|PF_X
        write_phdr(&mut img, 2, 4 | 2, 0x2000, 0x2000, 16, 64); // PF_R|PF_W (.data + .bss)
        img[0x1000..0x1008].copy_from_slice(&[0x93, 0x08, 0x80, 0x00, 0x73, 0x00, 0x00, 0x00]);
        img[0x2000..0x2004].copy_from_slice(&0xCAFE_BABEu32.to_le_bytes());
        img
    }

    #[test]
    fn build_system_accepts_large_shell_up_to_96k_and_caps_other_bins() {
        let tmp = TempDir::new("shell_cap");
        seed_bins(&tmp.0);

        let large_shell = vec![0x5Au8; IMAGE_CAP + 4096];
        fs::write(tmp.0.join("shell"), &large_shell).unwrap();
        let img_bytes = build_system(&tmp.0).expect("52 KiB shell must pack cleanly");
        let parsed = Image::parse(&img_bytes).expect("packed system image must parse");
        assert_eq!(parsed.find("shell"), Some(large_shell.as_slice()));

        let max_shell = vec![0xA5u8; SHELL_IMAGE_CAP];
        fs::write(tmp.0.join("shell"), &max_shell).unwrap();
        let img_bytes = build_system(&tmp.0).expect("96 KiB shell must pack cleanly");
        let parsed = Image::parse(&img_bytes).expect("packed 96 KiB shell image must parse");
        assert_eq!(parsed.find("shell").unwrap().len(), SHELL_IMAGE_CAP);

        fs::write(tmp.0.join("shell"), vec![0x33u8; SHELL_IMAGE_CAP + 1]).unwrap();
        let err = build_system(&tmp.0).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        fs::write(tmp.0.join("shell"), &large_shell).unwrap();
        fs::write(tmp.0.join("echo"), vec![0x11u8; IMAGE_CAP + 1]).unwrap();
        let err = build_system(&tmp.0).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn build_services_and_boot_bundle_enforce_wx_pie_and_leave_guard_page_unmapped() {
        let tmp = TempDir::new("services_and_boot_bundle");
        let valid_pie = synthetic_pie_elf(false);
        for &name in service_image::SERVICE_NAMES {
            fs::write(tmp.0.join(name), &valid_pie).unwrap();
        }
        let packed = build_services(&tmp.0).expect("7 valid PIE services must pack");
        let parsed = ServiceImage::parse(&packed).expect("ServiceImage must parse");
        for &name in service_image::SERVICE_NAMES {
            assert_eq!(parsed.find(name), Some(valid_pie.as_slice()));
        }

        // W^X violation must be rejected by build_services
        fs::write(tmp.0.join("service-vfs"), synthetic_pie_elf(true)).unwrap();
        assert!(build_services(&tmp.0).is_err());

        // Boot bundle pre-relocates PM (3 seg pages + 16 stack pages) and MM (3 seg pages + 8 stack pages)
        let bundle = build_boot_bundle(&valid_pie, &valid_pie).expect("valid boot bundle");
        let hdr = unsafe { &*(bundle.as_ptr() as *const BootBundleHeader) };
        assert_eq!(hdr.magic, BOOT_BUNDLE_MAGIC);
        assert_eq!(hdr.pm.page_count as usize, 3 + PM_BOOT_STACK_PAGES);
        assert_eq!(hdr.mm.page_count as usize, 3 + MM_BOOT_STACK_PAGES);
        assert_eq!(
            hdr.total_boot_pages as usize,
            2 + (3 + PM_BOOT_STACK_PAGES) + (3 + MM_BOOT_STACK_PAGES)
        );
        assert_eq!(bundle.len(), (hdr.total_boot_pages as usize - 1) * PAGE_SIZE);

        for proc_desc in [&hdr.pm, &hdr.mm] {
            assert_eq!(proc_desc.entry_va as usize, PIE_DEFAULT_BASE + 0x1000);
            assert_eq!(proc_desc.user_sp as usize, USER_STACK_TOP_VA);
            let pages = &proc_desc.pages[..proc_desc.page_count as usize];
            assert_eq!(pages[0].perm as usize, PAGE_PERM_R);
            assert_eq!(pages[1].perm as usize, PAGE_PERM_RX);
            assert_eq!(pages[2].perm as usize, PAGE_PERM_RW);
            for p in pages {
                // Strict W^X and Guard Page unmapped invariant
                assert_ne!((p.perm as usize) & 0b110, 0b110);
                assert_ne!(p.va as usize, USER_STACK_GUARD_VA);
            }
        }
    }
}
