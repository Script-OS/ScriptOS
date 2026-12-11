//! 以工作区单调时钟等待指定秒数，等待时让出当前时间片；成功静默退出。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::{is_help_opt, parse_secs};
use sos_app::{arg, monotonic_ticks, write, yield_wait};

sos_app::entry!(sleep_main);

const TICKS_PER_SECOND: u64 = 10_000_000;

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
    let Some(secs) = parse_secs(raw) else {
        write(b"sleep: invalid seconds\n");
        return 1;
    };
    if secs != 0 {
        let deadline = monotonic_ticks().saturating_add(secs as u64 * TICKS_PER_SECOND);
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
