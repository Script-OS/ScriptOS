//! 以工作区单调时钟等待指定秒数，等待时让出当前时间片；成功静默退出。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::{is_help_opt, parse_secs};
use sos_app::{arg, monotonic_ticks, write, yield_wait};

sos_app::entry!(sleep_main);

const TICKS_PER_SECOND: u64 = 10_000_000;
const TICKS_PER_MS: u64 = 10_000;

fn parse_ms_suffix(raw: &str) -> Option<u64> {
    let digits = raw.strip_suffix("ms")?;
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok().map(|ms| ms * TICKS_PER_MS)
}

fn sleep_main() -> u32 {
    let (Some(raw), None) = (arg(0).and_then(|s| core::str::from_utf8(s).ok()), arg(1)) else {
        write(b"sleep: usage: sleep <secs>\n");
        return 1;
    };
    if is_help_opt(raw) {
        write(
            b"sleep - Pause execution for N seconds\n\n\
Usage: sleep <secs>\n\n\
Example: sleep 5\n",
        );
        return 0;
    }
    let Some(wait_ticks) = parse_ms_suffix(raw)
        .or_else(|| parse_secs(raw).map(|s| s as u64 * TICKS_PER_SECOND))
    else {
        write(b"sleep: invalid seconds\n");
        return 1;
    };
    if wait_ticks != 0 {
        let deadline = monotonic_ticks().saturating_add(wait_ticks);
        loop {
            let now = monotonic_ticks();
            if now >= deadline {
                break;
            }
            yield_wait((deadline - now).min(200_000));
        }
    }
    0
}

#[cfg(not(target_os = "none"))]
fn main() {
    std::process::exit(sleep_main() as i32);
}
