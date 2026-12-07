//! 以工作区单调时钟等待指定秒数，等待时让出当前时间片。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::parse_secs;
use sos_app::{arg, monotonic_ticks, write, yield_now};

sos_app::entry!(main);

const TICKS_PER_SECOND: u64 = 10_000_000;

fn main() {
    let (Some(raw), None) = (arg(0).and_then(|s| core::str::from_utf8(s).ok()), arg(1)) else {
        write(b"sleep: usage: sleep <secs>\n");
        return;
    };
    let Some(secs) = parse_secs(raw) else {
        write(b"sleep: invalid seconds (structured, not silent)\n");
        return;
    };
    if secs != 0 {
        let deadline = monotonic_ticks().saturating_add(secs as u64 * TICKS_PER_SECOND);
        while monotonic_ticks() < deadline {
            yield_now();
        }
    }
    write(b"sleep ");
    write(raw.as_bytes());
    write(b" -> ok\n");
}
