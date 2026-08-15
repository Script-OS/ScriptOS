#!/bin/sh
# rustsbi-qemu 固件构建与校验（Task A 定义；Task D1 平台事实起改为固定 commit 源码构建）。
#
# 固件来源与治理（2026-08-13 起）：
# - **源码构建**：git 固定 commit（rustsbi-qemu 仓库 main 分支）+ 本地补丁
#   `fw-patches/`（见下）+ 固定 nightly 工具链 + riscv64imac-unknown-none-elf
#   目标 + 产物 bin sha256 锁定。
# - **补丁集**：
#   1. rustsbi-qemu-nakedasm-srst.patch：① QEMU 11 SRST 兼容性修复（test 设备
#      写入后停机等待优雅关机请求，替代 sifive-test-device 的 pass()/fail()
#      的 `-> !` + unreachable——旧路径在 QEMU 11 必然 M 态 panic 并与主循环
#      关机请求竞态，退出码 0/255 抖动，见 docs/PLAN.md Task D「D1 平台事实」）；
#      ② 该仓库自身 naked 函数内 `asm!` → `naked_asm!`（新版 rustc E0787）；
#      ③ `#![allow(static_mut_refs)]`（新版 rustc 的 deny lint）。
#   2. fast-trap-naked.patch / aclint-naked.patch：依赖 crate（0.0.1 / 0.0.0，
#      static.crates.io 下载 + sha256 锁定）的 naked 函数内 `asm!` →
#      `naked_asm!`（同为 E0787）；经 workspace Cargo.toml 的
#      [patch.crates-io] 指向 vendor 目录生效。
#   3. rustsbi-qemu-getchar-nonblock.patch（Task J D47，2026-08-15）：legacy
#      console_getchar（a7=2）由阻塞 spin 改为非阻塞——有数据返回字符
#      （0..=255）、无数据返回 -1（usize::MAX）。ScriptOS 输入模型
#      （内核不缓存 + shell 层 getchar 轮询 + yield）要求非阻塞语义；
#      阻塞版会把整个 guest 冻结在 M 态 spin 直到宿主注入下一字节。
# - **工具链固定原因**：rustsbi-qemu 及其依赖在 naked 函数中使用 `asm!`，新版
#   rustc 已是硬错误（E0787）；本脚本已打补丁改用 `naked_asm!`，工具链固定
#   nightly-2025-03-15（`naked_asm!` 已可用、其余行为与本补丁集验证一致）。
# - **旧下载路径弃用原因（保留记录）**：Unreleased release 资产（main 分支 CI
#   构建，横幅 0.2.0-alpha.3）在 QEMU 11.0.3 上 SRST shutdown 走
#   sifive_test_device pass()/fail()（`-> !` + unreachable!()）——写 MMIO 后
#   必触发 M 态 panic，panic handler 再调 system_reset(FAILURE) 与 QEMU 主循环
#   的优雅关机请求（qemu_system_shutdown_request_with_code，函数返回）竞态，
#   退出码 0/255 抖动（架构师 5 次复验 2 次 255；D1 更长场景放大竞态窗口）。
#   本脚本即旧脚本头部注释所写「升级路径」的首次触发。
# - 升级路径：若未来 QEMU 改变 sifive_test 语义或上游 rustsbi-qemu 修复 SRST，
#   重新评估 commit/补丁/工具链并回填产物 sha256（勿直接放行新 sha）。
#
# 用法：./build-fw.sh（可从任意目录调用；幂等：固件就位且 sha256 校验通过则直接退出 0）
set -u
cd "$(dirname "$0")"

FW_COMMIT="b82151acee79c36bb73955a266b9ed7adb86fdb3"
FW_TOOLCHAIN="nightly-2025-03-15"
FW_TARGET="riscv64imac-unknown-none-elf"
FW_REPO="https://github.com/rustsbi/rustsbi-qemu"
FW_BIN_SHA256="94978ea4d8217db1f9fceaa48179da53e58f41fa7a39d39be8ac46190487694a"
FW_DIR="target/fw"
FW_SRC="$FW_DIR/rustsbi-qemu-src"
FW_BIN="$FW_DIR/rustsbi-qemu.bin"
PATCH_MAIN="$(pwd)/fw-patches/rustsbi-qemu-nakedasm-srst.patch"
PATCH_FT="$(pwd)/fw-patches/fast-trap-naked.patch"
PATCH_AC="$(pwd)/fw-patches/aclint-naked.patch"
PATCH_J="$(pwd)/fw-patches/rustsbi-qemu-getchar-nonblock.patch"
CRATE_FT_URL="https://static.crates.io/crates/fast-trap/fast-trap-0.0.1.crate"
CRATE_FT_SHA256="7fbe69badc2e0dc98ad2787648fa140b5772d24b49e9a6b180a67e1348f7544c"
CRATE_AC_URL="https://static.crates.io/crates/aclint/aclint-0.0.0.crate"
CRATE_AC_SHA256="8a01ba40421eca6c4f1afcedd8465fba6d9e5ef8e0e13060d0141e4cded4ab4a"

# macOS 无 sha256sum 时回退 shasum -a 256
sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

# 幂等：固件已就位且 sha256 校验通过 → 直接退出 0，不重复构建。
if [ -f "$FW_BIN" ] && [ "$(sha256_file "$FW_BIN")" = "$FW_BIN_SHA256" ]; then
    echo "固件已存在且校验通过: $FW_BIN"
    exit 0
fi

if ! command -v rustup >/dev/null 2>&1; then
    echo "错误: 需要 rustup（固定工具链构建）" >&2
    exit 1
fi
if ! command -v git >/dev/null 2>&1; then
    echo "错误: 需要 git（获取固定 commit 源码）" >&2
    exit 1
fi

mkdir -p "$FW_DIR"

# ---- 1. 获取源码（固定 commit）----
if [ ! -d "$FW_SRC/.git" ]; then
    echo "获取 rustsbi-qemu 源码（固定 commit ${FW_COMMIT}）..."
    git init -q "$FW_SRC" \
        && git -C "$FW_SRC" remote add origin "$FW_REPO" \
        && git -C "$FW_SRC" fetch -q --depth 1 origin "$FW_COMMIT" \
        && git -C "$FW_SRC" checkout -q FETCH_HEAD \
        || rm -rf "$FW_SRC"
fi
if [ ! -d "$FW_SRC/.git" ]; then
    echo "错误: 无法获取 rustsbi-qemu 源码（网络不可用？）" >&2
    echo "  处理: 人工放置源码到 $FW_SRC（git 仓库，HEAD = $FW_COMMIT），重跑本脚本" >&2
    exit 1
fi
ACTUAL_COMMIT=$(git -C "$FW_SRC" rev-parse HEAD)
if [ "$ACTUAL_COMMIT" != "$FW_COMMIT" ]; then
    echo "错误: 源码 commit 不匹配（期望 ${FW_COMMIT}，实际 ${ACTUAL_COMMIT}）" >&2
    exit 1
fi

# ---- 2. 应用主补丁（SRST + naked_asm + lints；幂等：已应用则跳过）----
if [ ! -f "$PATCH_MAIN" ]; then
    echo "错误: 缺少补丁 $PATCH_MAIN" >&2
    exit 1
fi
if git -C "$FW_SRC" apply --check "$PATCH_MAIN" 2>/dev/null; then
    git -C "$FW_SRC" apply "$PATCH_MAIN" || {
        echo "错误: 补丁应用失败: $PATCH_MAIN" >&2
        exit 1
    }
    echo "已应用主补丁: $PATCH_MAIN"
else
    echo "主补丁已应用（幂等跳过）"
fi
if ! grep -q "QEMU 11 兼容性修复" "$FW_SRC/rustsbi-qemu/src/qemu_test.rs"; then
    echo "错误: 补丁未生效（qemu_test.rs 缺修复标记注释）" >&2
    exit 1
fi

# ---- 2a. 应用 getchar 非阻塞补丁（Task J D47；幂等：标记注释检测）----
if [ ! -f "$PATCH_J" ]; then
    echo "错误: 缺少补丁 $PATCH_J" >&2
    exit 1
fi
if git -C "$FW_SRC" apply --check "$PATCH_J" 2>/dev/null; then
    git -C "$FW_SRC" apply "$PATCH_J" || {
        echo "错误: 补丁应用失败: $PATCH_J" >&2
        exit 1
    }
    echo "已应用 getchar 非阻塞补丁: $PATCH_J"
else
    echo "getchar 非阻塞补丁已应用（幂等跳过）"
fi
if ! grep -q "ScriptOS fw-patch (Task J D47)" "$FW_SRC/rustsbi-qemu/src/main.rs"; then
    echo "错误: 补丁未生效（main.rs 缺 getchar 非阻塞标记注释）" >&2
    exit 1
fi

# ---- 2b. vendor 依赖 crate（fast-trap/aclint 打 naked_asm 补丁）----
vendor_crate() {
    name="$1"; url="$2"; sha="$3"; patch="$4"; dirname="$5"
    if [ -f "$FW_SRC/vendor/$dirname/.patched" ]; then
        echo "vendor $name 已就位（幂等跳过）"
        return 0
    fi
    mkdir -p "$FW_SRC/vendor"
    crate_tmp="$(pwd)/$FW_SRC/vendor/$dirname.crate.tmp.$$"
    if ! (curl -fSL --retry 3 -o "$crate_tmp" "$url" || wget -O "$crate_tmp" "$url"); then
        echo "错误: 下载 $name crate 失败: $url" >&2
        rm -f "$crate_tmp"
        exit 1
    fi
    actual=$(sha256_file "$crate_tmp")
    if [ "$actual" != "$sha" ]; then
        echo "错误: $name crate sha256 校验失败（期望 $sha，实际 $actual）" >&2
        rm -f "$crate_tmp"
        exit 1
    fi
    rm -rf "$FW_SRC/vendor/$dirname" "$FW_SRC/vendor/$dirname-0.0.1" "$FW_SRC/vendor/$dirname-0.0.0"
    ( cd "$FW_SRC/vendor" && tar xzf "$crate_tmp" ) || { echo "错误: 解包 $name 失败" >&2; rm -f "$crate_tmp"; exit 1; }
    rm -f "$crate_tmp"
    # .crate 解出 <name>-<version>/，重命名为固定目录
    extracted=$(cd "$FW_SRC/vendor" && ls -d "$dirname"-* 2>/dev/null | head -1)
    [ -n "$extracted" ] || { echo "错误: 未找到解包目录 $dirname-*" >&2; exit 1; }
    mv "$FW_SRC/vendor/$extracted" "$FW_SRC/vendor/$dirname"
    # 应用 naked_asm 补丁（-p2：去掉 vendor/<dirname>/ 前缀）
    ( cd "$FW_SRC/vendor/$dirname" && patch -p2 -s < "$patch" ) || {
        echo "错误: $name 补丁应用失败: $patch" >&2
        exit 1
    }
    touch "$FW_SRC/vendor/$dirname/.patched"
    echo "vendor $name 补丁已应用"
}
vendor_crate "fast-trap" "$CRATE_FT_URL" "$CRATE_FT_SHA256" "$PATCH_FT" "fast-trap"
vendor_crate "aclint" "$CRATE_AC_URL" "$CRATE_AC_SHA256" "$PATCH_AC" "aclint"

# ---- 2c. workspace Cargo.toml 追加 [patch.crates-io]（幂等）----
if ! grep -q "\[patch.crates-io\]" "$FW_SRC/Cargo.toml"; then
    cat >> "$FW_SRC/Cargo.toml" <<'PATCH_EOF'

[patch.crates-io]
aclint = { path = "vendor/aclint" }
fast-trap = { path = "vendor/fast-trap" }
PATCH_EOF
    echo "workspace [patch.crates-io] 已追加"
fi

# ---- 3. 固定工具链与目标检查 ----
RUSTC="$(rustup which rustc --toolchain "$FW_TOOLCHAIN" 2>/dev/null)" || {
    echo "错误: 缺少固定工具链 ${FW_TOOLCHAIN}" >&2
    echo "  安装: rustup toolchain install ${FW_TOOLCHAIN} --profile minimal" >&2
    echo "        rustup target add ${FW_TARGET} --toolchain ${FW_TOOLCHAIN}" >&2
    exit 1
}
CARGO="$(rustup which cargo --toolchain "$FW_TOOLCHAIN" 2>/dev/null)" || {
    echo "错误: 缺少固定工具链 ${FW_TOOLCHAIN} 的 cargo" >&2
    exit 1
}
if ! rustup target list --toolchain "$FW_TOOLCHAIN" --installed 2>/dev/null | grep -q "$FW_TARGET"; then
    echo "错误: 工具链 ${FW_TOOLCHAIN} 缺少目标 ${FW_TARGET}" >&2
    echo "  安装: rustup target add ${FW_TARGET} --toolchain ${FW_TOOLCHAIN}" >&2
    exit 1
fi

# ---- 4. 构建 rustsbi-qemu（release；--remap-path-prefix 把构建/依赖路径
#         从产物中固定化，保证跨机器 sha256 可复现）----
echo "构建 rustsbi-qemu（${FW_TOOLCHAIN} + ${FW_TARGET}，commit ${FW_COMMIT}）..."
FW_RUSTFLAGS="--remap-path-prefix=$FW_SRC=/rustsbi-qemu-src --remap-path-prefix=$HOME/.cargo=/cargo"
( cd "$FW_SRC" \
    && RUSTC="$RUSTC" RUSTFLAGS="$FW_RUSTFLAGS" "$CARGO" build --release -p rustsbi-qemu --target "$FW_TARGET" ) \
    || {
        echo "错误: rustsbi-qemu 构建失败" >&2
        exit 1
    }
FW_ELF="$FW_SRC/target/$FW_TARGET/release/rustsbi-qemu"
if [ ! -f "$FW_ELF" ]; then
    echo "错误: 构建产物缺失: $FW_ELF" >&2
    exit 1
fi

# ---- 5. ELF -> 平铺 bin（objcopy 按可用性回退；系统 llvm-objcopy 优先，
#         rustup 工具链的 llvm-tools 组件常缺 llvm-objcopy）----
OBJCOPY=""
for candidate in \
    "$(command -v llvm-objcopy 2>/dev/null)" \
    "$(command -v objcopy 2>/dev/null)" \
    "$(command -v rust-objcopy 2>/dev/null)"; do
    if [ -n "$candidate" ] && [ -x "$candidate" ]; then
        OBJCOPY="$candidate"
        break
    fi
done
if [ -z "$OBJCOPY" ]; then
    echo "错误: 缺少 objcopy（llvm-objcopy / rust-objcopy / objcopy）" >&2
    echo "  安装: rustup component add llvm-tools-preview --toolchain ${FW_TOOLCHAIN}" >&2
    exit 1
fi

FW_BIN_TMP="$FW_BIN.tmp.$$"
trap 'rm -f "$FW_BIN_TMP"' EXIT HUP INT TERM
"$OBJCOPY" -O binary "$FW_ELF" "$FW_BIN_TMP" || {
    echo "错误: objcopy 转换失败" >&2
    exit 1
}

# ---- 6. 产物 sha256 锁定 ----
ACTUAL=$(sha256_file "$FW_BIN_TMP")
if [ "$ACTUAL" != "$FW_BIN_SHA256" ]; then
    echo "错误: 固件 bin sha256 校验失败（源码/工具链/补丁任一变化都会导致）" >&2
    echo "  期望: $FW_BIN_SHA256" >&2
    echo "  实际: $ACTUAL" >&2
    echo "  处理: 不要直接改 sha256 放行；先评估差异来源（commit/补丁/工具链），" >&2
    echo "        确认后再回填本脚本的 FW_BIN_SHA256。" >&2
    exit 1
fi
mv "$FW_BIN_TMP" "$FW_BIN"
echo "固件就绪: ${FW_BIN}（sha256 校验通过，构建自 commit ${FW_COMMIT}）"
exit 0
