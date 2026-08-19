#!/bin/sh
# Task M5（D55）E3：幂等生成 src/bin/<name>.rs 骨架 + Cargo.toml [[bin]]。
# 剩余手工步骤见 COREUTILS.md §7（登记 / 打包 / 测试 / 注入 / 文档）。
set -eu
cd "$(dirname "$0")"
if [ $# -ne 1 ]; then
    echo "usage: new-command.sh <name>" >&2
    exit 2
fi
name=$1
case "$name" in
    ''|*[!a-z0-9_-]*)
        echo "错误: 命令名须为 [a-z0-9_-]+" >&2
        exit 2
        ;;
esac
bin="src/bin/${name}.rs"
if [ ! -f "$bin" ]; then
    cat > "$bin" <<EOF
//! apps/bin/${name} —— \` ${name} \` = /bin/${name}。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol};
#[cfg(target_arch = "riscv64")]
use sos_services::console::putstr;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-${name}: boot at VA 0x40000000\\n");
    }
    client::wait_go();
    let _ = argc();
    let _ = arg(0);
    putstr("${name}: not implemented\\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-${name}");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
EOF
    echo "created $bin"
else
    echo "skip $bin (exists)"
fi
if ! grep -q "name = \"${name}\"" Cargo.toml; then
    printf '\n[[bin]]\nname = "%s"\npath = "src/bin/%s.rs"\n' "$name" "$name" >> Cargo.toml
    echo "appended Cargo.toml [[bin]] ${name}"
else
    echo "skip Cargo.toml [[bin]] ${name} (exists)"
fi
echo "remaining (COREUTILS.md §7):"
echo "  3. sos-services bin_protocol: TAG + BIN_APPS row"
echo "  4. run.sh: BIN_SPECS (fat-root/bin/<name>)"
echo "  5. tests/cmd_tests.rs: table + logic tests"
echo "  6. service_pm populated line"
echo "  7. apps-shell help_grouped + is_path_cmd if needed"
echo "  8. normal_retry.sh inject"
echo "  9. run.sh NORMAL judgment"
echo "  10. COREUTILS/ROADMAP/PLAN/README index"
