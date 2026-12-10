#!/bin/sh
# ScriptOS 固件构建与校验（Task A 定义；D57/S2 preflight 升级，2026-08-17）。
#
# 固件来源与治理（2026-08-17 起）：
# - **源码构建**：git 固定 commit（rustsbi/rustsbi 仓库 main）+ 仓库内固定
#   Cargo.lock + **补丁集 =
#   恰此一项**（fw-patches/rustsbi-prototyper-medeleg-delegation.patch，D57-A
#   决策）+ 固定 nightly 工具链 + riscv64gc-unknown-none-elf 目标 + 产物 bin
#   sha256 锁定。
# - **新固件** = RustSBI Prototyper（rustsbi 0.4.1 系，jump 模式——直接跳转
#   0x80200000 交接 boot crate；上游 commit b317b309，2026-08-17 评估锁定）。
#   旧 rustsbi-qemu 仓库已归档（b82151a = 原锁定 commit），旧路径废弃。
# - **补丁集 = 恰此一项（D57-A，2026-08-17）**：上游 main.rs:171-180 无条件
#   清除 medeleg bit2/bit4（illegal-instruction / load-misaligned；bit0 上游
#   本就未清）——QEMU 11 陷阱交付序（cpu_helper.c:2355-2358）先判 medeleg
#   再判 hedeleg/vsmode_exc，清除这些位会遮蔽 H 扩展 hedeleg 委派（VU/VS
#   陷阱改投 M，delegate 软件转发无 H 处理 → mret V=1 落入 HS stvec →
#   guest 页表取指 fault → 内核 PANIC scause=0xc @ 0x80200f5c，'D' run
#   crash 链确定性死亡）。本补丁仅移除 bit2/bit4 的清除（保留 bit9
#   ecall-from-HS 与 bit6 store/AMO misaligned 在 M 态的真实 M 陷阱处理），
#   恢复 medeleg → S(HS) → hedeleg bit2 → VS stvec 的 F1b 死亡接管链。
#   旧 4 补丁（nakedasm-srst / fast-trap-naked / aclint-naked /
#   getchar-nonblock）全部废弃删除——SRST 上游已修（直写 MMIO + wfi 停机，
#   退出码 0 确定性）；naked asm! 上游已修（prototyper 自身零
#   asm!-in-naked，aclint/fast-trap 升级为 git rev 依赖且已 naked_asm! 化）；
#   getchar 上游原生非阻塞（无数据返回 usize::MAX）。补丁集出现第二项或
#   未知改动 → 停止反馈，重新评估上游版本/决策。
# - **工具链固定原因**：上游 workspace rust-toolchain.toml pin nightly-2026-05-11
#   （edition 2024 + rustsbi 0.4.1 需 rustc ≥ 1.88；3 个近期 nightly 干净构建
#   中选定）。构建需 `-Zbuild-std=core,alloc`（requires rust-src 组件）+ 目标
#   riscv64gc-unknown-none-elf（rustc 内建目标，build-std 下**无需** rustup
#   target add——评估实测；rustlib 下仅需 rust-src）+ RUSTFLAGS
#   `-C relocation-model=pie -C link-arg=-pie`（上游 xtask 协议）。
# - **config.toml**：构建前把 prototyper/prototyper/config/default.toml 复制到
#   <源码根>/target/config.toml——cfg.rs 的 include_toml!("../../target/config.toml")
#   编译期嵌入（jump_address=0x80200000 / num_hart_max=8 等）。
# - **依赖闭包**：上游 workspace 不提交 Cargo.lock；ScriptOS 将审核后的完整
#   lock 固定为 `fw-lock/rustsbi-prototyper.Cargo.lock`，构建前逐字节复制并用
#   `--locked` 拒绝解析漂移。只锁 commit/工具链而不锁依赖不能称为可复现。
# - **跨路径/跨镜像源可复现**：把实际源码树、有效 CARGO_HOME、registry/src/*
#   各镜像源目录与固定 rustc 的 rust-src 源码分别映射到 `/rustsbi`、`/cargo`、
#   `/cargo/registry/src/crates`、`/rust-src`；build-std 与依赖 panic 路径不保留
#   机器绝对路径或镜像源目录名。
# - **升级路径**：若未来升级 commit/工具链，先重新评估平台事实（SRST/
#   getchar/Sstc/委派配置），再构建并**实测回填**产物 sha256（勿直接放行
#   评估/他人提供的 sha——本脚本第 7 步是构建后实测校验，只认实测值）。
#
# 用法：./build-fw.sh（可从任意目录调用；幂等：固件就位且 sha256 校验通过则直接退出 0）
set -u
cd "$(dirname "$0")"
SCRIPT_DIR="$PWD"

FW_COMMIT="b317b3092d0d508bd8248f1d06dc8e0d144b4f21"
FW_TOOLCHAIN="nightly-2026-05-11"
FW_TARGET="riscv64gc-unknown-none-elf"
FW_REPO="https://github.com/rustsbi/rustsbi"
FW_BIN_SHA256="0b0feec4d8b2f07ad69086d1e6bea72269deebe3eb489c34828be7650bd8a1b9"
FW_PATCH="rustsbi-prototyper-medeleg-delegation.patch"
FW_PATCH_PATH="$SCRIPT_DIR/fw-patches/$FW_PATCH"
FW_LOCK_PATH="$SCRIPT_DIR/fw-lock/rustsbi-prototyper.Cargo.lock"
FW_LOCK_SHA256="cbb9097eed47692bd8bd3669c4c321af9a99ebbf76405cb53a183497822d1f60"
FW_DIR="target/fw"
FW_SRC="$FW_DIR/rustsbi-upstream"
FW_BIN="$FW_DIR/rustsbi-prototyper.bin"
FW_CONFIG_SRC="$FW_SRC/prototyper/prototyper/config/default.toml"

# macOS 无 sha256sum 时回退 shasum -a 256
sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

# 即使命中本地 artifact，也先验证仓库内供应链输入；否则损坏的 lock/patch 会被
# 历史 bin 静默遮蔽，下一台机器才失败。
if [ ! -f "$FW_PATCH_PATH" ]; then
    echo "错误: 缺少补丁文件 ${FW_PATCH_PATH}（D57-A 补丁集 = 恰此一项）" >&2
    exit 1
fi
if [ ! -f "$FW_LOCK_PATH" ] || [ "$(sha256_file "$FW_LOCK_PATH")" != "$FW_LOCK_SHA256" ]; then
    echo "错误: 固件依赖锁缺失或内容漂移: ${FW_LOCK_PATH}" >&2
    exit 1
fi

# 幂等：供应链输入与固件 artifact 摘要都通过 → 直接退出 0，不重复构建。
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
    echo "获取 rustsbi 源码（固定 commit ${FW_COMMIT}）..."
    git init -q "$FW_SRC" \
        && git -C "$FW_SRC" remote add origin "$FW_REPO" \
        && git -C "$FW_SRC" fetch -q --depth 1 origin "$FW_COMMIT" \
        && git -C "$FW_SRC" checkout -q FETCH_HEAD \
        || rm -rf "$FW_SRC"
fi
if [ ! -d "$FW_SRC/.git" ]; then
    echo "错误: 无法获取 rustsbi 源码（网络不可用？）" >&2
    echo "  处理: 人工放置源码到 ${FW_SRC}（git 仓库，HEAD = ${FW_COMMIT}），重跑本脚本" >&2
    exit 1
fi
ACTUAL_COMMIT=$(git -C "$FW_SRC" rev-parse HEAD)
if [ "$ACTUAL_COMMIT" != "$FW_COMMIT" ]; then
    echo "错误: 源码 commit 不匹配（期望 ${FW_COMMIT}，实际 ${ACTUAL_COMMIT}）" >&2
    exit 1
fi

# ---- 2. 补丁集断言（D57-A）：源码树改动必须恰为已知补丁一项 ----
DIRTY=$(git -C "$FW_SRC" status --porcelain)
case "$DIRTY" in
    "")
        git -C "$FW_SRC" apply --check "$FW_PATCH_PATH" || {
            echo "错误: 补丁 ${FW_PATCH} 无法应用到 commit ${FW_COMMIT}（上下文漂移？先评估）" >&2
            exit 1
        }
        git -C "$FW_SRC" apply "$FW_PATCH_PATH" || {
            echo "错误: 补丁 ${FW_PATCH} 应用失败" >&2
            exit 1
        }
        echo "已应用补丁: ${FW_PATCH}（D57-A：medeleg bit2/bit4 委派保留，恢复 H 扩展 hedeleg 链）"
        ;;
    " M prototyper/prototyper/src/main.rs")
        ;;
    *)
        echo "错误: 源码树有未知改动（D57-A 补丁集 = 恰此一项 ${FW_PATCH}；出现其它差异先评估，不得加补丁）:" >&2
        git -C "$FW_SRC" status --porcelain >&2
        exit 1
        ;;
esac
# 内容级校验：工作树 diff 必须与补丁文件逐字节一致——补丁文件上的额外/缺失
# 修改同样拒收，并顺带锁定补丁内容完整性（porcelain 只查文件名，抓不到
# 同一文件内的第二处改动）。
if ! git -C "$FW_SRC" diff | cmp -s - "$FW_PATCH_PATH"; then
    echo "错误: 源码树改动与补丁 ${FW_PATCH} 内容不一致（额外/缺失修改或补丁漂移）:" >&2
    git -C "$FW_SRC" status --porcelain >&2
    exit 1
fi

# ---- 3. 构建期 config.toml（include_toml! 编译期嵌入；幂等复制）----
FW_CONFIG="$FW_SRC/target/config.toml"
if [ ! -f "$FW_CONFIG_SRC" ]; then
    echo "错误: 缺少 default.toml: $FW_CONFIG_SRC" >&2
    exit 1
fi
mkdir -p "$FW_SRC/target"
cp "$FW_CONFIG_SRC" "$FW_CONFIG"
# 上游刻意忽略 workspace Cargo.lock；这里由 ScriptOS 供应链输入覆盖，并在
# cargo 侧用 --locked 再次保证不会修改/重解析。
cp "$FW_LOCK_PATH" "$FW_SRC/Cargo.lock"

# ---- 4. 固定工具链检查（-Zbuild-std 需 rust-src 组件；target 无需预装——
#        riscv64gc-unknown-none-elf 是 rustc 内建目标，build-std 自源编译）----
RUSTC="$(rustup which rustc --toolchain "$FW_TOOLCHAIN" 2>/dev/null)" || {
    echo "错误: 缺少固定工具链 ${FW_TOOLCHAIN}" >&2
    echo "  安装: rustup toolchain install ${FW_TOOLCHAIN} --profile minimal" >&2
    echo "        rustup component add rust-src --toolchain ${FW_TOOLCHAIN}" >&2
    exit 1
}
CARGO="$(rustup which cargo --toolchain "$FW_TOOLCHAIN" 2>/dev/null)" || {
    echo "错误: 缺少固定工具链 ${FW_TOOLCHAIN} 的 cargo" >&2
    exit 1
}
if ! rustup component list --toolchain "$FW_TOOLCHAIN" --installed 2>/dev/null | grep -q "rust-src"; then
    echo "错误: 工具链 ${FW_TOOLCHAIN} 缺少 rust-src 组件（-Zbuild-std=core,alloc 需要）" >&2
    echo "  安装: rustup component add rust-src --toolchain ${FW_TOOLCHAIN}" >&2
    exit 1
fi

# ---- 5. 构建 rustsbi-prototyper（release + jump 模式；复刻上游 xtask 协议：
#        -Zbuild-std=core,alloc + pie + remap-path 跨机可复现）----
echo "构建 rustsbi-prototyper（${FW_TOOLCHAIN} + ${FW_TARGET}，commit ${FW_COMMIT}，补丁 ${FW_PATCH}）..."
FW_SRC_ABS="$(CDPATH= cd -P "$FW_SRC" && pwd)" || {
    echo "错误: 无法解析固件源码绝对路径: $FW_SRC" >&2
    exit 1
}
if [ -n "${CARGO_HOME:-}" ]; then
    case "$CARGO_HOME" in
        /*) CARGO_HOME_PATH="$CARGO_HOME" ;;
        *) CARGO_HOME_PATH="$FW_SRC_ABS/$CARGO_HOME" ;;
    esac
else
    CARGO_HOME_PATH="$HOME/.cargo"
fi
mkdir -p "$CARGO_HOME_PATH" || {
    echo "错误: 无法准备 Cargo home: $CARGO_HOME_PATH" >&2
    exit 1
}
CARGO_HOME_EFFECTIVE="$(CDPATH= cd -P "$CARGO_HOME_PATH" && pwd)" || {
    echo "错误: 无法解析有效 Cargo home: $CARGO_HOME_PATH" >&2
    exit 1
}
RUST_SRC_PATH="$(CDPATH= cd -P "$(dirname "$RUSTC")/../lib/rustlib/src/rust" && pwd)" || {
    echo "错误: 无法解析固定工具链 rust-src 路径" >&2
    exit 1
}
FW_RUSTFLAGS="-C relocation-model=pie -C link-arg=-pie --remap-path-prefix=$FW_SRC_ABS=/rustsbi --remap-path-prefix=$CARGO_HOME_EFFECTIVE=/cargo --remap-path-prefix=$RUST_SRC_PATH=/rust-src"
for reg_dir in "$CARGO_HOME_EFFECTIVE"/registry/src/*; do
    if [ -d "$reg_dir" ]; then
        FW_RUSTFLAGS="$FW_RUSTFLAGS --remap-path-prefix=$reg_dir=/cargo/registry/src/crates"
    fi
done
( CDPATH= cd -P "$FW_SRC" \
    && CARGO_HOME="$CARGO_HOME_EFFECTIVE" RUSTC="$RUSTC" RUSTFLAGS="$FW_RUSTFLAGS" "$CARGO" build --release \
        -p rustsbi-prototyper --target "$FW_TARGET" --features jump \
        -Zbuild-std=core,alloc --locked ) \
    || {
        echo "错误: rustsbi-prototyper 构建失败" >&2
        exit 1
    }
FW_ELF="$FW_SRC/target/$FW_TARGET/release/rustsbi-prototyper"
if [ ! -f "$FW_ELF" ]; then
    echo "错误: 构建产物缺失: $FW_ELF" >&2
    exit 1
fi

# ---- 6. ELF -> 平铺 bin（objcopy 按可用性回退）----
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
    echo "错误: 缺少 objcopy（llvm-objcopy / objcopy / rust-objcopy）" >&2
    echo "  安装: brew install llvm 或 rustup component add llvm-tools-preview --toolchain ${FW_TOOLCHAIN}" >&2
    exit 1
fi

FW_BIN_TMP="$FW_BIN.tmp.$$"
trap 'rm -f "$FW_BIN_TMP"' EXIT HUP INT TERM
"$OBJCOPY" -O binary "$FW_ELF" "$FW_BIN_TMP" || {
    echo "错误: objcopy 转换失败" >&2
    exit 1
}

# ---- 7. 产物 sha256 锁定 ----
ACTUAL=$(sha256_file "$FW_BIN_TMP")
if [ "$ACTUAL" != "$FW_BIN_SHA256" ]; then
    echo "错误: 固件 bin sha256 校验失败（源码/工具链/依赖任一变化都会导致）" >&2
    echo "  期望: $FW_BIN_SHA256" >&2
    echo "  实际: $ACTUAL" >&2
    echo "  处理: 不要直接改 sha256 放行；先评估差异来源（commit/工具链/依赖锁），" >&2
    echo "        确认后构建实测再回填本脚本的 FW_BIN_SHA256。" >&2
    exit 1
fi
if [ -d "$FW_BIN" ]; then
    echo "错误: 固件发布目标是目录: $FW_BIN" >&2
    exit 1
fi
if ! mv "$FW_BIN_TMP" "$FW_BIN"; then
    echo "错误: 固件发布失败: $FW_BIN" >&2
    exit 1
fi
if [ ! -f "$FW_BIN" ] || [ "$(sha256_file "$FW_BIN")" != "$FW_BIN_SHA256" ]; then
    echo "错误: 固件发布后目标文件缺失或摘要不匹配: $FW_BIN" >&2
    exit 1
fi
echo "固件就绪: ${FW_BIN}（sha256 校验通过，构建自 commit ${FW_COMMIT} + locked dependency closure + 补丁 ${FW_PATCH}）"
exit 0
