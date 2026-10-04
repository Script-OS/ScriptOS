//! apps/bin/rm —— Task M2（D52）+ M6：`rm [-r] <path>` = /bin/rm。
//!
//! 无 `-r`：目录 → EISDIR（vfs 既有）。有 `-r`：LS 递归 + RM 自底向上。
//! 证据行 `rm <path> -> ok` / `rm -r <path> -> ok`。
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
    arg, argc, exit_protocol, parse_ls_entry, parse_opts, resolve_path, ParseOptsErr,
    FIND_MAX_DEPTH, SHELL_PATH_MAX,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::putstr;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_LS, CMD_RM, CMD_STAT, ERR_ISDIR};

#[cfg(target_arch = "riscv64")]
const OPT_R: u32 = 1 << 0;
#[cfg(target_arch = "riscv64")]
const KIND_DIR: u64 = 2;
#[cfg(target_arch = "riscv64")]
const LIST_CAP: usize = 1024;

#[cfg(target_arch = "riscv64")]
fn rm_tree(path: &str, depth: usize) -> u32 {
    let (err, kind, _) = client::vfs_io(CMD_STAT, path, 0);
    if err != 0 {
        return err;
    }
    if kind == KIND_DIR {
        if depth >= FIND_MAX_DEPTH {
            return ERR_ISDIR;
        }
        let (lerr, len, _) = client::vfs_io(CMD_LS, path, 0);
        if lerr != 0 {
            return lerr;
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
            let (name, _) = match parse_ls_entry(line) {
                Some(v) => v,
                None => continue,
            };
            let mut child = [0u8; SHELL_PATH_MAX];
            let cl = resolve_path(path.as_bytes(), name, &mut child);
            let child_s = match core::str::from_utf8(&child[..cl]) {
                Ok(s) if !s.is_empty() => s,
                _ => continue,
            };
            let e = rm_tree(child_s, depth + 1);
            if e != 0 {
                return e;
            }
        }
    }
    client::vfs_io(CMD_RM, path, 0).0
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-rm: boot at VA 0x40000000 (M2/M6 /bin command app, D52)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let n = unsafe { argc() };
    let mut argv = [""; 16];
    let mut i = 0usize;
    while i < n && i < 16 {
        // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
        argv[i] = unsafe { arg(i) }.unwrap_or("");
        i += 1;
    }
    let parsed = match parse_opts(&argv[..n], b"r") {
        Ok(p) => p,
        Err(ParseOptsErr::Unknown(ch)) => {
            putstr("rm: unknown option -");
            let buf = [ch];
            if let Ok(s) = core::str::from_utf8(&buf) {
                putstr(s);
            }
            putstr(" (structured, not silent)\n");
            exit_protocol();
        }
        Err(ParseOptsErr::Combined) => {
            putstr("rm: usage: rm [-r] <path> (structured, not silent)\n");
            exit_protocol();
        }
    };
    if parsed.pos >= n || n - parsed.pos != 1 {
        putstr("rm: usage: rm [-r] <path>\n");
        exit_protocol();
    }
    let path = argv[parsed.pos];
    if path.is_empty() {
        putstr("rm: usage: rm [-r] <path>\n");
        exit_protocol();
    }
    let recursive = parsed.bits & OPT_R != 0;
    let err = if recursive {
        rm_tree(path, 0)
    } else {
        client::vfs_io(CMD_RM, path, 0).0
    };
    if err == 0 {
        if recursive {
            putstr("rm -r ");
        } else {
            putstr("rm ");
        }
        putstr(path);
        putstr(" -> ok\n");
    } else {
        if recursive {
            putstr("rm -r ");
        } else {
            putstr("rm ");
        }
        putstr(path);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-rm");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
