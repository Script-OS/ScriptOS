#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

sos_app::entry!(main);

fn main() {
    let (Some(digits), Some(text)) = (sos_app::arg(0), sos_app::arg(1)) else {
        return;
    };
    let mut count = 0u16;
    for &byte in digits {
        if !byte.is_ascii_digit() {
            return;
        }
        let Some(next) = count
            .checked_mul(10)
            .and_then(|n| n.checked_add((byte - b'0') as u16))
        else {
            return;
        };
        count = next;
    }
    for _ in 0..count {
        sos_app::write(text);
    }
}
