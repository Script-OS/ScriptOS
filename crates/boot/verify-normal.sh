#!/bin/sh
# Task K NORMAL 管道验证驱动：轮询提示符 "sos> " 出现后按 sleep 节奏注入
# 命令序列（每条 < 16 字节——UART RX FIFO 16B 不溢出）。用法：
#   ./verify-normal.sh <run_id> <out_prefix>
# 输入侧为 subshell，run.sh interactive 的 QEMU 退出后 printf 触发
# SIGPIPE 自然结束。外层需 timeout 兜底。
set -u
RUN_ID="$1"
OUT_PREFIX="$2"
cd "$(dirname "$0")"

# 清残留：上一轮 timeout 被 kill 的 QEMU/echo helper 可能仍占端口 18001
# （QEMU -netdev listen 绑定失败 = 退出码 1 的 flake 源）。
pkill -f "net_echo.py" 2>/dev/null
pkill -f "qemu-system-riscv64" 2>/dev/null
sleep 1

(
  # 轮询提示符（上限 120s；NORMAL 启动 ~10-20s；M3 起提示符带 cwd =
  # "sos:/>"）
  i=0
  while [ "$i" -lt 240 ]; do
    if grep -q "sos:/>" target/boot.log 2>/dev/null; then
      break
    fi
    sleep 0.5
    i=$((i + 1))
  done
  printf 'echo hi\n'
  sleep 2
  printf 'ps\n'
  sleep 2
  printf 'run hello\n'
  sleep 6
  printf 'snapshot s1\n'
  sleep 2
  printf 'caps\n'
  sleep 2
  printf 'blktest\n'
  sleep 3
  printf 'rollback main\n'
  sleep 2
  printf 'exit\n'
) | ./run.sh interactive > "${OUT_PREFIX}.out" 2>&1
STATUS=$?
echo "NORMAL_RUN_ID=${RUN_ID} EXIT=${STATUS}"
exit "$STATUS"
