#!/bin/sh
# Task K NORMAL 管道验证驱动：轮询提示符 "sos> " 出现后按 sleep 节奏注入
# 命令序列（每条 < 16 字节——UART RX FIFO 16B 不溢出）。用法：
#   ./verify-normal.sh <run_id> <out_prefix>
# 输入侧与 run.sh 均为本轮 child；结束或外部信号时显式终止并回收。
# 外层需 timeout 兜底。
set -u
RUN_ID="$1"
OUT_PREFIX="$2"
cd "$(dirname "$0")"

INPUT_DIR=$(mktemp -d "${TMPDIR:-/tmp}/scriptos-normal.XXXXXX") || exit 1
INPUT_FIFO="$INPUT_DIR/input"
PRODUCER_PID=
RUN_PID=
stop_owned_child() {
  owned_pid=$1
  [ -n "$owned_pid" ] || return 0
  kill "$owned_pid" 2>/dev/null || :
  wait "$owned_pid" 2>/dev/null || :
}
cleanup_owned_children() {
  trap - 0 HUP INT TERM
  stop_owned_child "$RUN_PID"
  stop_owned_child "$PRODUCER_PID"
  [ ! -e "$INPUT_FIFO" ] || rm -f "$INPUT_FIFO"
  rmdir "$INPUT_DIR" 2>/dev/null || :
}
trap cleanup_owned_children 0
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
mkfifo "$INPUT_FIFO" || exit 1

(
  producer_sleep_pid=
  producer_stop() {
    trap - HUP INT TERM
    [ -z "$producer_sleep_pid" ] || {
      kill "$producer_sleep_pid" 2>/dev/null || :
      wait "$producer_sleep_pid" 2>/dev/null || :
    }
    exit 143
  }
  trap producer_stop HUP INT TERM
  sleep() {
    command sleep "$@" &
    producer_sleep_pid=$!
    wait "$producer_sleep_pid"
    sleep_status=$?
    producer_sleep_pid=
    return "$sleep_status"
  }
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
) > "$INPUT_FIFO" &
PRODUCER_PID=$!
./run.sh interactive < "$INPUT_FIFO" > "${OUT_PREFIX}.out" 2>&1 &
RUN_PID=$!
wait "$RUN_PID"
STATUS=$?
RUN_PID=
stop_owned_child "$PRODUCER_PID"
PRODUCER_PID=
echo "NORMAL_RUN_ID=${RUN_ID} EXIT=${STATUS}"
exit "$STATUS"
