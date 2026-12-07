#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

sos_app::entry!(main);

fn write_hex(value: u32) {
    for index in (0..8).rev() {
        let digit = (value >> (index * 4)) & 15;
        sos_app::write(&[b"0123456789abcdef"[digit as usize]]);
    }
}

fn main() {
    let mut buffer = [0u8; 37];
    let mut count = 0u32;
    let mut hash = 0x811c_9dc5u32;
    loop {
        let n = sos_app::read(&mut buffer);
        if n == 0 {
            break;
        }
        count += n as u32;
        for &byte in buffer.iter().take(n) {
            hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        }
    }
    write_hex(count);
    sos_app::write(b" ");
    write_hex(hash);
    sos_app::write(b"\n");
}
