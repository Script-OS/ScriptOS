#!/bin/sh
# NORMAL 管道验证重试驱动：宿主注入命令族全序列；早启动 flake（已入档
# hivebase 病类）→ 平静重试；每轮保留独立日志；成功后打印结果摘要。
# **三模式 debug 分级（2026-08-17）**：本驱动改跑 **interactive-debug
# （'D'）**——承载现 NORMAL 全判定集（run.sh 判定文案零改动）；纯净
# NORMAL（'N'）的新判定集由 run.sh interactive 直接执行（人工等价验证
# 序列另行注入，见 docs/PLAN.md 三模式分级行）。
# 注入时序自适应：轮询 boot.log 等双 workspace 提示符——A 的 "[A]sos:/>"
# 与 B 的 "[B]sos" 都出现后才开始注入（A boot 完成 → B 由 op 6 触发创建 →
# B 静默 boot ~15s；两者齐备 = 双栈就绪，此后 B 静默空转不污染 A 的
# 证据行）。上限 300s——boot 超时 = flake 失败进入下一轮。
# watchdog 自匹配防护：pgrep pattern 用字符类 [4]/[y] 写法——wrapper 的
# cmdline 含字面 "qemu-system-riscv6[4]" 不会被正则命中（否则 pgrep 先
# 匹配到自己的 wrapper、kill 自杀于 xargs 中途、QEMU 未被杀 → 尝试永久
# 挂起，实测踩坑）。
# **Task M3+N2+N3（2026-08-16）**：提示符带 cwd（sos:/> / sos:/tmp>）；
# 注入序列在 rollback main 之后追加 demo 命令族（about/feat/demo
# snapshot/caps/crash/blk/wasm/net/ws——demo net 的 simulated 限速轮
# ~20s、demo ws 8 次 exec，间隔取 5-6s 覆盖前台阻塞期；输入侧经管道
# 缓冲交付，FIFO/交付链加固见 W1）；watchdog 300s → 480s（序列总时长
# ~4-5min）。
# **Task W2（2026-08-16）**：demo ws 之后、exit 之前插入前台切换块——
# `ws switch 1`（op 5 → HS 设 B 前台）→ B 命令族（echo hi/ls/mkdir demo/
# run hello/ws list/run crash/ls——B 的独立 /bin/vfs/store 全链 + B 内
# 崩溃隔离证据：run crash 之后 ls 仍执行）→ `ws switch 0`（回 A）→ A
# 继续（ps/ls）→ exit 双收口。watchdog 480 → 1200s（B workspace 常驻使
# A 相位 ~2× 减速 + B 相位——全序列 ~8-10min，720s 实测不够）。
# **W2-FIX（2026-08-17）**：ws 块追加 `ws switch 2`（探针恒 spin Running
# 但非交互 → 结构化拒绝 + 前台不变）；切换块保持——switch 1 后 [B]sos
# 立即出现（shell 跳变检测重印，无需回车）与 switch 0 后 [A]sos 立即
# 出现的顺序判定在 run.sh interactive-debug 断言段（W2FIX_FLAT）。
cd /Users/lordcasser/workspace/projects/ScriptOS/crates/boot || exit 9
RC=1
for attempt in 1 2 3 4 5 6 7 8 9 10; do
  pgrep -f "qemu-system-riscv6[4]" | xargs -r kill 2>/dev/null
  pgrep -f "net_echo.p[y]" | xargs -r kill 2>/dev/null
  sleep 3
  echo "===== NORMAL attempt $attempt ====="
  ( sleep 1200; pgrep -f "qemu-system-riscv6[4]" | xargs -r kill 2>/dev/null ) &
  WATCH=$!
  ( n=0
    while [ $n -lt 150 ]; do
      grep -q "sos:/>" target/boot.log 2>/dev/null && grep -q "ws op: self -> ws id 1" target/boot.log 2>/dev/null && break
      n=$((n + 1)); sleep 2
    done
    sleep 1
    printf 'echo hi\n'; sleep 2
    printf 'cd /tmp\n'; sleep 2
    printf 'mkdir demo\n'; sleep 2
    printf 'write note.txt hello\n'; sleep 2
    printf 'cat note.txt\n'; sleep 2
    printf 'ls\n'; sleep 2
    printf 'rm note.txt\n'; sleep 2
    printf 'ps\n'; sleep 2
    printf 'nosuchcmd\n'; sleep 2
    printf 'run echo\n'; sleep 3
    printf 'run echo hello world\n'; sleep 3
    printf 'run hello\n'; sleep 5
    printf 'snapshot s1\n'; sleep 2
    printf 'caps\n'; sleep 2
    # ---- Task W1（D28）：ws 命令族全序列（/bin/ws exec 链 + syscall 12
    # 往返 + destroy→create 地址复用 + 动态 guest 轮转接入）。ws create
    # 后动态 guest W2 加入轮转（A 的真实时间片被 W2 的 20ms 片打断——间隔
    # 取 3s 覆盖生命周期往返）----
    # **W2-FIX（2026-08-17）**：ws status 2 之后追加 `ws switch 2`——
    # 探针自 W1 的「即刻终止（Dead）」改回恒 spin（Running）但非交互 →
    # HS 结构化拒绝 + 前台不变（用户实测缺陷 1/2 的回归判定；后续 A 命令
    # 继续执行 = 前台不变证据）。
    printf 'ws list\n'; sleep 2
    printf 'ws create\n'; sleep 3
    printf 'ws status 2\n'; sleep 2
    printf 'ws switch 2\n'; sleep 2
    printf 'ws destroy 2\n'; sleep 3
    printf 'ws create\n'; sleep 3
    printf 'ws restart 2\n'; sleep 3
    printf 'ws destroy 2\n'; sleep 3
    printf 'ws list\n'; sleep 2
    printf 'blktest\n'; sleep 4
    printf 'run crash\n'; sleep 5
    printf 'rollback main\n'; sleep 2
    # ---- Task N3（2026-08-16）：demo 命令族（shell 内建；全部经真实
    # 协议链——快照回滚经 vfs/store、caps 经 pm cap 命令组、crash 经
    # /bin/run exec + F1b、blk 经 /bin exec、wasm 说明 + ps 现状证据、
    # net 经 pm 按需创建/退出、ws 经 /bin/ws exec 链）。demo net 的
    # simulated 限速轮 ~20s、demo ws 8 次 exec——间隔 5-6s 覆盖前台
    # 阻塞期（输入经管道缓冲交付）----
    printf 'help\n'; sleep 3
    printf 'about\n'; sleep 3
    printf 'feat\n'; sleep 3
    printf 'demo snapshot\n'; sleep 5
    printf 'demo caps\n'; sleep 5
    printf 'demo crash\n'; sleep 6
    printf 'demo blk\n'; sleep 5
    printf 'demo wasm\n'; sleep 3
    printf 'demo net\n'; sleep 6
    printf 'demo ws\n'; sleep 6
    # ---- Task W2（2026-08-16）：前台切换 + B workspace 命令族 ----
    # ws switch 1（A 前台输入经真实通路 op 5 → HS 设 B 前台；此后注入的
    # 字符经 getchar 路由只交付 B 的内核——A 的 shell 读 NoData）→ B
    # 提示符 [B]sos:/>（boot 期已打印 + 命令回环）→ B 命令族。
    printf 'ws switch 1\n'; sleep 3
    printf 'echo hi\n'; sleep 3
    printf 'ls\n'; sleep 3
    printf 'mkdir demo\n'; sleep 3
    printf 'run hello\n'; sleep 6
    printf 'ws list\n'; sleep 3
    printf 'run crash\n'; sleep 6
    printf 'ls\n'; sleep 3
    # ---- 回 A：ws switch 0 → A 提示符 [A]sos:/> → A 命令继续 ----
    printf 'ws switch 0\n'; sleep 3
    printf 'ps\n'; sleep 2
    printf 'ls\n'; sleep 2
    printf 'exit\n'
  ) | ./run.sh interactive-debug > /tmp/normal_out_$attempt.txt 2>&1
  RC=$?
  kill $WATCH 2>/dev/null
  wait $WATCH 2>/dev/null
  cp target/boot.log /tmp/normal_log_$attempt.txt
  if [ "$RC" -eq 0 ]; then
    echo "SUCCESS attempt=$attempt"
    break
  fi
  echo "FAILED attempt=$attempt rc=$RC"
  grep -E "错误:|PANIC: unhandled|fatal: pid" /tmp/normal_out_$attempt.txt /tmp/normal_log_$attempt.txt 2>/dev/null | head -3
done
[ "$RC" -eq 0 ] && echo "DONE" || echo "FAILED"
exit $RC
