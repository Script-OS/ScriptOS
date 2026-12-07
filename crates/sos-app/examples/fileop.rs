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
        _ => write(b"usage: fileop list DIR | copy SRC DST | lease PATH (up to 512 bytes)\n"),
    }
}
