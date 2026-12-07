#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use sos_app::write;

sos_app::entry!(main);

fn hex(byte: u8) {
    let digits = b"0123456789abcdef";
    write(&[digits[(byte >> 4) as usize], digits[(byte & 15) as usize]]);
}

fn workspace_id(text: &[u8]) -> Option<u8> {
    if text.is_empty() {
        return None;
    }
    let mut id = 0u8;
    for &byte in text {
        if !byte.is_ascii_digit() {
            return None;
        }
        id = id.checked_mul(10)?.checked_add(byte - b'0')?;
    }
    Some(id)
}

fn send(dst: u8) {
    let mut data = [0; 33];
    let mut n = 0;
    while n < data.len() {
        let count = sos_app::read(&mut data[n..]);
        if count == 0 {
            break;
        }
        n += count;
    }
    let Some(frame) = data.get(..n) else { return };
    let result = sos_app::ws_send(dst, frame);
    write(b"send ");
    hex(dst);
    write(b" ");
    hex(n as u8);
    match result {
        Ok(()) => write(b" ok"),
        Err(err) => {
            write(b" error ");
            hex(err as u8);
        }
    }
    write(b"\n");
}

fn recv(label: &[u8]) {
    let mut data = [0xa5; 32];
    let result = sos_app::ws_recv(&mut data);
    write(b"recv ");
    write(label);
    match result {
        Ok((src, len)) => {
            write(b" ");
            hex(src);
            write(b" ");
            hex(len as u8);
            write(b" ");
            for &byte in data.iter().take(len) {
                hex(byte);
            }
        }
        Err(err) if data.iter().all(|&b| b == 0xa5) => {
            write(b" error ");
            hex(err as u8);
        }
        Err(_) => write(b" changed buffer on error"),
    }
    write(b"\n");
}

fn main() {
    match (sos_app::arg(0), sos_app::arg(1)) {
        (Some(b"send"), Some(id)) => {
            if let Some(dst) = workspace_id(id) {
                send(dst);
            }
        }
        (Some(b"recv"), tag) => recv(tag.unwrap_or(b"frame")),
        _ => write(b"usage: frame send DST < FILE | frame recv [LABEL]\n"),
    }
}
