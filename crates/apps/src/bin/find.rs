//! apps/bin/find —— Task M6 + FIND-1：`find <dir> {-name <pat>|-newer <ref>}`。
//!
//! vfs LS 递归（深度上限 8）。`-name` = 名字子串（非 glob）。
//! `-newer` = STAT mtime 严格大于 ref（0 = 未知，不命中）。每命中一行
//! `find: <path>`，摘要 `find <dir> -> N matches`。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{
    arg, argc, exit_protocol, mtime_is_newer, name_matches, parse_ls_entry, resolve_path,
    FIND_MAX_DEPTH, SHELL_PATH_MAX,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::CMD_LS;

#[cfg(target_arch = "riscv64")]
const LIST_CAP: usize = 1024;

#[cfg(target_arch = "riscv64")]
#[derive(Clone, Copy)]
enum Filter<'a> {
    Name(&'a [u8]),
    Newer(u64),
}

#[cfg(target_arch = "riscv64")]
fn walk(dir: &str, filter: Filter, depth: usize, hits: &mut usize) {
    let (err, len, _) = client::vfs_io(CMD_LS, dir, 0);
    if err != 0 {
        if depth == 0 {
            putstr("find ");
            putstr(dir);
            putstr(" -> ");
            putstr(client::vfs_err_name(err));
            putstr(" (structured, not silent)\n");
        }
        return;
    }
    let n = (len as usize).min(LIST_CAP);
    let mut listing = [0u8; LIST_CAP];
    for i in 0..n {
        listing[i] = unsafe { core::ptr::read_volatile((client::DATA_VA + i) as *const u8) };
    }
    let mut i = 0usize;
    while i < n {
        let start = i;
        while i < n && listing[i] != b'\n' {
            i += 1;
        }
        let line = &listing[start..i];
        if i < n {
            i += 1;
        }
        let (name, is_dir) = match parse_ls_entry(line) {
            Some(v) => v,
            None => continue,
        };
        let mut child = [0u8; SHELL_PATH_MAX];
        let cl = resolve_path(dir.as_bytes(), name, &mut child);
        let child_s = match core::str::from_utf8(&child[..cl]) {
            Ok(s) if !s.is_empty() => s,
            _ => continue,
        };
        let keep = match filter {
            Filter::Name(pat) => name_matches(name, pat),
            Filter::Newer(refer) => {
                let (st, _, _, mt) = client::vfs_stat(child_s);
                st == 0 && mtime_is_newer(mt, refer)
            }
        };
        if keep {
            putstr("find: ");
            putstr(child_s);
            putstr("\n");
            *hits += 1;
        }
        if is_dir && depth + 1 < FIND_MAX_DEPTH {
            walk(child_s, filter, depth + 1, hits);
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-find: boot at VA 0x40000000 (M6 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } != 3 {
        putstr("find: usage: find <dir> {-name <pat>|-newer <ref>}\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let dir = match unsafe { arg(0) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("find: usage: find <dir> {-name <pat>|-newer <ref>}\n");
            exit_protocol();
        }
    };
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let pred = unsafe { arg(1) };
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let val = unsafe { arg(2) };
    let filter = match (pred, val) {
        (Some("-name"), Some(p)) => Filter::Name(p.as_bytes()),
        (Some("-newer"), Some(r)) => {
            let (st, _, _, mt) = client::vfs_stat(r);
            if st != 0 {
                putstr("find ");
                putstr(r);
                putstr(" -> ");
                putstr(client::vfs_err_name(st));
                putstr(" (structured, not silent)\n");
                exit_protocol();
            }
            Filter::Newer(mt)
        }
        _ => {
            putstr("find: usage: find <dir> {-name <pat>|-newer <ref>}\n");
            exit_protocol();
        }
    };
    let mut hits = 0usize;
    walk(dir, filter, 0, &mut hits);
    putstr("find ");
    putstr(dir);
    putstr(" -> ");
    putdec(hits);
    putstr(" matches\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-find");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
