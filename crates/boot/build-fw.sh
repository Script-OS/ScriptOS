#!/bin/sh
# rustsbi-qemu 固件获取与校验（Task A，ARCHITECTURE.md D27 启动链的 M 态固件）。
#
# 固件来源与治理：
# - 资产：rustsbi-qemu GitHub release 的 "Unreleased" 资产（main 分支 CI 构建），
#   固件横幅实测为 "RustSBI-QEMU Version 0.2.0-alpha.3"，QEMU 11.0.3 实测可用。
# - 锁定方式：gz 文件的 sha256 写死在本脚本；资产一旦被 CI 滚动更新，校验即失败并
#   显式退出（不静默放行）。
# - 为什么不用 v0.2.0-alpha.2 预编译产物：2022 年的 release 产物在 QEMU 11.0.3 上
#   无任何输出（实测否决），无法构成真实启动链。
# - 升级路径：若 Unreleased 资产 sha256 失配或不可用，改为 git checkout 固定 commit
#   + 本地源码构建（同样锁定 commit 与产物 sha），再回填本脚本的 URL 与 sha256。
#
# 用法：./build-fw.sh（可从任意目录调用；幂等：固件就位且缓存 gz 校验通过则直接退出 0）
set -u
cd "$(dirname "$0")"

FW_URL="https://github.com/rustsbi/rustsbi-qemu/releases/download/Unreleased/rustsbi-qemu-release.gz"
FW_GZ_SHA256="0f571eb3e3aa77528ff9109dd0f02f3920c1e79a22947336600ffe2d93b5af24"
FW_DIR="target/fw"
FW_GZ="$FW_DIR/rustsbi-qemu-release.gz"
FW_BIN="$FW_DIR/rustsbi-qemu.bin"

# macOS 无 sha256sum 时回退 shasum -a 256
sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

# 幂等：固件已就位且缓存 gz 校验通过 → 直接退出 0，不重复下载。
if [ -f "$FW_BIN" ] && [ -f "$FW_GZ" ] && [ "$(sha256_file "$FW_GZ")" = "$FW_GZ_SHA256" ]; then
    echo "固件已存在且校验通过: $FW_BIN"
    exit 0
fi

mkdir -p "$FW_DIR"

echo "下载 rustsbi-qemu 固件（Unreleased 资产 = main 分支 CI 构建，横幅 0.2.0-alpha.3）..."
TMP_GZ="$FW_GZ.tmp.$$"
trap 'rm -f "$TMP_GZ"' EXIT HUP INT TERM

if command -v curl >/dev/null 2>&1; then
    curl -fSL --retry 3 -o "$TMP_GZ" "$FW_URL" || {
        echo "错误: 固件下载失败: $FW_URL" >&2
        exit 1
    }
elif command -v wget >/dev/null 2>&1; then
    wget -O "$TMP_GZ" "$FW_URL" || {
        echo "错误: 固件下载失败: $FW_URL" >&2
        exit 1
    }
else
    echo "错误: 需要 curl 或 wget 下载固件" >&2
    exit 1
fi

ACTUAL=$(sha256_file "$TMP_GZ")
if [ "$ACTUAL" != "$FW_GZ_SHA256" ]; then
    echo "错误: 固件 gz 文件 sha256 校验失败（Unreleased 资产可能已被 CI 滚动更新）" >&2
    echo "  期望: $FW_GZ_SHA256" >&2
    echo "  实际: $ACTUAL" >&2
    echo "  处理: 不要直接改 sha256 放行；应评估资产变化，必要时走固定 commit 源码构建路径" >&2
    echo "        （见本脚本头部注释的升级路径），再回填 URL 与 sha256。" >&2
    rm -f "$TMP_GZ"
    exit 1
fi

gunzip -c "$TMP_GZ" > "$FW_BIN.tmp.$$"
mv "$FW_BIN.tmp.$$" "$FW_BIN"
mv "$TMP_GZ" "$FW_GZ"
echo "固件就绪: ${FW_BIN}（gz sha256 校验通过）"
exit 0
