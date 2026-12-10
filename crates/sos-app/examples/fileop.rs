#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use sos_app::{fs, write};

sos_app::entry!(main);

fn number(n: u32) {
    if n >= 10 {
        number(n / 10);
    }
    write(&[b'0' + (n % 10) as u8]);
}

fn error(op: &[u8], path: &[u8], code: u32) {
    write(op);
    write(b" ");
    write(path);
    write(b" error ");
    number(code);
    write(b"\n");
}

fn main() {
    let mut buf = [0; 512];
    match (sos_app::arg(0), sos_app::arg(1), sos_app::arg(2)) {
        (Some(b"list"), Some(path), None) => match fs::list(path, &mut buf) {
            Ok(n) => {
                if let Some(entries) = buf.get(..n) {
                    write(entries);
                }
            }
            Err(code) => error(b"list", path, code),
        },
        (Some(b"copy"), Some(src), Some(dst)) => {
            let n = match fs::read(src, &mut buf) {
                Ok(n) => n,
                Err(code) => return error(b"read", src, code),
            };
            if let Some(data) = buf.get(..n) {
                match fs::write(dst, data) {
                    Ok(written) => {
                        number(written as u32);
                        write(b" bytes copied\n");
                    }
                    Err(code) => error(b"write", dst, code),
                }
            }
        }
        (Some(b"lease"), Some(path), None) => {
            let first = match fs::read(path, &mut buf) {
                Ok(n) => n,
                Err(code) => return error(b"read", path, code),
            };
            loop {
                if let Err(code) = fs::read(path, &mut buf) {
                    write(b"lease ");
                    write(path);
                    write(b" read ");
                    number(first as u32);
                    write(b" then error ");
                    number(code);
                    write(b"\n");
                    break;
                }
            }
        }
        (Some(b"mark"), Some(path), Some(class)) => {
            let local_only = match class {
                b"sync" => false,
                b"local-only" => true,
                _ => return error(b"mark", path, shared::app_fs::INVALID),
            };
            match fs::set_sync_class(path, local_only) {
                Ok(()) => {
                    write(b"mark ");
                    write(path);
                    write(b" = ");
                    write(class);
                    write(b"\n");
                }
                Err(code) => error(b"mark", path, code),
            }
        }
        (Some(b"sync-class"), Some(path), None) => match fs::get_sync_class(path) {
            Ok(local_only) => {
                write(b"sync-class ");
                write(path);
                write(if local_only {
                    b" = local-only\n"
                } else {
                    b" = sync\n"
                });
            }
            Err(code) => error(b"sync-class", path, code),
        },
        _ => write(b"usage: fileop list DIR | copy SRC DST | lease PATH | mark PATH CLASS | sync-class PATH\n"),
    }
}
