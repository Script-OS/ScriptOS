//! 双轨（`wasm32v1-none` + `riscv64`）零堆无栈协程实机演示模块（ADR-T10）。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use sos_app::coro::{join2, sleep_ticks, yield_now, Channel, LocalExecutor};

sos_app::entry!(app_main);

fn app_main() -> u32 {
    let ex = LocalExecutor::new();
    let ch: Channel<u32, 2> = Channel::new();
    let (count, sum) = ex.block_on(join2(
        async {
            for v in [7u32, 11, 13, 19] {
                if ch.send(v).await.is_err() {
                    return 0u32;
                }
                yield_now().await;
            }
            ch.close();
            4u32
        },
        async {
            let mut total = 0u32;
            while let Some(v) = ch.recv().await {
                total += v;
            }
            sleep_ticks(10_000).await;
            total
        },
    ));
    if count != 4 || sum != 50 || ex.polls() < 3 {
        return 1;
    }
    sos_app::write(sos_app::arg(0).unwrap_or(b"coro"));
    sos_app::write(b": dual-track coro ok (tasks=2, msgs=4, sum=50)\n");
    0
}

#[cfg(not(target_os = "none"))]
fn main() {
    assert_eq!(app_main(), 0);
}
