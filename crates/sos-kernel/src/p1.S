# ScriptOS sos-kernel 进程 P1（Task C2 前导 + Task D1/D2 服务客户端）。
#
# 约束：PIC（无绝对重定位）、不用栈（print_str 仅用 ra）、纯寄存器 + ecall；
# 内核复制到用户 HPA（0x86800000），在 VU 模式经独立 Sv39 根（VA 0x40000000，
# U=1）执行。D1 起 P1 持独立根页表（E5），VA 不变。
#
# syscall 编号与 Message 布局按 shared/ 契约硬编码（D31 固化 1-4；D1 追加 5-8）：
#   a7=1 print（a0=字符）
#   a7=2 yield（CORE-1 register canary 的真实 trap/schedule 往返）
#   a7=3 ipc_send（a0=recver pid、a1=消息指针；a0 返回 Error）
#   a7=4 ipc_recv（a0=消息指针；空队列 → Blocked，唤醒后 a0=Success 且
#       缓冲区已回填）
#   Message：sender@0、recver@4、payload@8（共 40 字节；见 shared::Message）
#
# 进程槽（proc.rs）：P1=0、PM（service-pm）=1（well-known pid 1，D33）、
# MM（service-mm）=2、IP（service-ipc-reg）=3（well-known pid 2/3，D34）、
# P2=4、P3=5 —— D2 起 P2/P3 为 well-known 服务让位（D1 为 slot 2/3），
# 证据文字「P1/P2/P3」不回归。
#
# C2 前导（D1 弹性队列 + D2 阈值预扩容下）：send ×16 到 P2（slot 4；第 5 条
# 触发满时扩容 4→8、第 8 条后触发阈值预扩容 8→16，内核日志区分
# "grew"/"pre-expanded"）→ 第 17 条池耗尽 QueueFull → send pid 999
# InvalidPid → recv（空 → Blocked）→ 被 P2 回发唤醒 → 校验 0xC1C1C1C1
# → 'K'（OK）/'X'（FAIL）。
# D1 阶段（真实 IPC 服务调用，D33；D57 回归① 序无关收包）：构建创建请求
# → send 到 PM → recv 循环（判别 sender：PM 回复 vs P3 hello，不假设到达
# 序——D31 只保证同接收者 FIFO，跨发送者序不在契约内）→ 两包齐后按
# 规范序校验/打印（Error==Success 且 pid==5；P3 魔数 0xD1D1D1D1）
# → send done 给 PM（D1 OK）→ D2 阶段。
# 请求/回复布局（与 sos-services/src/lib.rs 协议常量互指）：
#   创建请求 payload[0]=命令 1、[4..8]=镜像大小 u32 LE、
#   [8..16]=镜像 HPA u64 LE（client-test @ 0x86E00000）、[16..24]=目标 VA u64 LE
#   回复 payload[0]=命令回显、[4..8]=Error u32 LE、[8..16]=pid u64 LE
#
# D2 阶段（D34，真实 IPC 服务调用）：
#   recv P3 bye（0xE6D3B7E5，P3 退出信号——P3 send 后立即 exit，保证其
#   4 池槽归还后预扩容才发起，池余量确定）→
#   MM（pid 2）alloc（payload[0]=1）→ 回复校验 err==0、块 VA==0x50000000、
#   块 HPA==0x85600000 → 写魔数到 VA 0x50000000 读回校验（真实映射硬证据）
#   → free（payload[0]=2、[4..12]=块 HPA）→ 再 alloc 同一块（复用证据）→
#   IPC-REG（pid 3）register（payload[0]=1、[4..8]=名字 u32 LE "PM  "、
#   [8..12]=pid 1）→ lookup 命中 pid 1 → lookup 未知名字（"????"）→
#   err==5（NotFound，可见性语义）→
#   预扩容触发：send 一条给 P2（队列 count 12 ≥ 16/2 → 内核
#   "pre-expanded: 16 -> 32 (threshold)"）→
#   E6 回收重试（MM ping，payload[0]=3）：尝试 1 填满 → 第 18 条 QueueFull
#   （池 64：MM 洪水中 grow 4→8 + pre-expand 8→16 后余 8 < 16，真实耗尽）→
#   yield 让 MM 排空（内核打印归因行）→ 尝试 2 成功 → 尝试 3 再填满
#   QueueFull → yield → 尝试 4 成功 → done（payload[0]=3）→ IPC-REG
#   （打印 D2 OK 后 exit，内核终局 SRST shutdown）→ C1 交替打印循环。

    .section .text.p1, "ax"
    .globl p1_start
    .globl p1_end
    .option norvc            # 保证 4 字节指令、sepc+4 语义正确
p1_start:
    # ---- Task K（2026-08-15）+ 三模式 debug 分级（2026-08-17）：
    # 启动模式字节检查 ----
    # 读 VA 0x89000020（cache 区经内核共享中间表 U=1 R 映射，VU 直读；
    # run.sh 生成 shared-cache.bin offset 0x20）——'N'（纯净 NORMAL）与
    # 'D'（应用级 debug）均跳过全部 C2/D1/D2 证据与请求、静默 yield 循环
    # （pm 在 NORMAL 面下不依赖 P1 请求；测试归测试，测试不影响系统正常
    # 运行）。'V' 及其它任何值 → VERIFY 流程（防御性默认：值非三态一律
    # VERIFY，与内核 mmu.rs 同纪律）。
    lui     t0, 0x89000
    slli    t0, t0, 32
    srli    t0, t0, 32          # 规范地址 0x89000000（bit31=1，li 会符号扩展）
    lbu     t1, 0x20(t0)        # offset 0x20 = 模式字节
    li      t2, 'N'
    beq     t1, t2, p1_normal_silent
    li      t2, 'D'
    beq     t1, t2, p1_normal_silent
    j       p1_verify_start
p1_normal_silent:
    # NORMAL：静默 yield 循环（不打印、不收发；调度器跳过 Blocked 语义由
    # yield 主动让出替代——保持 Running 参与轮转，无任何输出）
    li      a7, 2               # SYSCALL_YIELD
    ecall
    j       p1_normal_silent
p1_verify_start:
    # ---- C2 前导：send ×16 到 P2（slot 4；扩容证据见内核日志）----
    li      s0, 0
1:
    li      a0, 4               # recver pid = P2（D2：MM/IP 占 well-known 2/3）
    la      a1, p1_msg1         # 消息指针（pc-relative）
    li      a7, 3               # SYSCALL_IPC_SEND
    ecall
    addi    s0, s0, 1
    li      t0, 16
    blt     s0, t0, 1b
    # ---- 第 17 条 send → QueueFull（队列 16/16、池余量不足翻倍 → 内核证据行）----
    li      a0, 4
    la      a1, p1_msg1
    li      a7, 3
    ecall
    # ---- send 到不存在 pid → InvalidPid（内核证据行）----
    li      a0, 999
    la      a1, p1_msg1
    li      a7, 3
    ecall
    # ---- recv（队列空 → Blocked；P2 回发投递时唤醒并回填 p1_msg2）----
    la      s1, p1_msg2            # 保存缓冲指针（a0 将被内核写为返回值）
    mv      a0, s1
    li      a7, 4               # SYSCALL_IPC_RECV
    ecall
    # ---- 校验回发魔数（payload @ offset 8）----
    # 注意 lwu（零扩展）：LLVM MC 的 li 对 32 位常量物化精确 64 位值
    # （零扩展，2026-08-13 实测 disasm），与 C2 结论一致。
    lwu     t0, 8(s1)
    li      t1, 0xC1C1C1C1
    bne     t0, t1, 2f
    li      a0, 'K'             # IPC roundtrip OK（P1 侧）
    li      a7, 1
    ecall
    j       3f
2:
    li      a0, 'X'             # 魔数不匹配（失败可见）
    li      a7, 1
    ecall
3:
    # ---- D1 阶段：创建请求 → PM（pid 1）----
    # Message 布局：sender@0、recver@4、payload@8 —— 字段一律按 payload
    # 相对偏移写（+8）：payload[0]=命令、[4..8]=大小、[8..16]=HPA、[16..24]=VA。
    la      s0, p1_msg3
    li      t0, 1
    sb      t0, 8(s0)           # payload[0] = 命令 1（创建进程）
    li      t0, 0x200000
    sw      t0, 12(s0)          # payload[4..8] = 镜像大小（2MiB 区块粒度）
    li      t0, 0x86E00000
    sd      t0, 16(s0)          # payload[8..16] = 镜像 HPA（client-test）
    li      t0, 0x40000000
    sd      t0, 24(s0)          # payload[16..24] = 目标 VA
    li      a0, 1               # recver pid = PM（well-known pid 1，D33）
    mv      a1, s0
    li      a7, 3
    ecall
    # ---- D1 序无关收包（D57 回归① / D31 契约）----
    # PM handle_create 在回复前还有 cap/watch/负向打印段；P3 创建后立即
    # 发 hello。D31 只保证同接收者 FIFO，不保证跨发送者序——新固件相位
    # 漂移使时间片边界落入 create→回复窗口，P3 hello 可先于 PM 回复到达。
    # 正当修复 = 按 sender 判别后缓冲，齐包再按规范序校验/打印。
    # s2=got_pm  s3=got_p3  s4=pm_ok  s5=p3_ok（D2 起全部复用，本段后作废）
    li      s2, 0
    li      s3, 0
    li      s4, 0
    li      s5, 0
    la      s1, p1_msg4
d1_recv:
    mv      a0, s1
    li      a7, 4               # SYSCALL_IPC_RECV
    ecall
    lwu     t0, 0(s1)           # Message.sender
    li      t1, 1               # PM well-known pid
    beq     t0, t1, d1_is_pm
    li      t1, 5               # P3 = slot 5
    beq     t0, t1, d1_is_p3
    # 未知 sender：丢弃再收（不计入 got_*，防误关循环）
    j       d1_recv
d1_is_pm:
    bnez    s2, d1_pm_dup       # 重复 PM 回复 → 可见失败
    li      s2, 1
    # 校验：payload[4..8]=Error（0=Success）、[8..16]=pid（5）
    # Message 偏移 = payload 偏移 + 8
    lwu     t0, 12(s1)
    bnez    t0, d1_check
    ld      t0, 16(s1)
    li      t1, 5
    bne     t0, t1, d1_check
    li      s4, 1
    j       d1_check
d1_pm_dup:
    li      s4, 0
    j       d1_check
d1_is_p3:
    bnez    s3, d1_p3_dup       # 重复 / 过早 bye → 可见失败
    li      s3, 1
    lwu     t0, 8(s1)           # payload[0..4] = P3 魔数
    li      t1, 0xD1D1D1D1
    bne     t0, t1, d1_check
    li      s5, 1
    j       d1_check
d1_p3_dup:
    li      s5, 0               # 只打 P3；不改已校验的 PM 标志
d1_check:
    beqz    s2, d1_recv
    beqz    s3, d1_recv
    # 两包齐：规范序打印（PM 再 P3），与到达序无关——判定锚点逐字
    beqz    s4, 4f
    la      t2, p1_str_reply_ok
    jal     ra, print_str
    j       5f
4:
    la      t2, p1_str_reply_bad
    jal     ra, print_str
5:
    beqz    s5, 6f
    la      t2, p1_str_p3_ok
    jal     ra, print_str
    j       7f
6:
    la      t2, p1_str_p3_bad
    jal     ra, print_str
7:
    # ---- done → PM（PM 打印 D1 OK 后 process_exit；D2 阶段继续）----
    li      t0, 2
    sb      t0, 8(s1)           # payload[0] = 命令 2（done）
    li      a0, 1
    mv      a1, s1
    li      a7, 3
    ecall
    # ---- D2 阶段（D34）----
    # 0) recv P3 bye（P3 send 后立即 exit → 此后池余量确定，预扩容必触发）
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    lwu     t0, 8(s1)           # payload[0..4] = bye 魔数 0xE6D3B7E5
    li      t1, 0xE6D3B7E5
    bne     t0, t1, 20f
    la      t2, p1_str_bye_ok
    jal     ra, print_str
    j       21f
20:
    la      t2, p1_str_bye_bad
    jal     ra, print_str
    j       d2_abort
21:
    # 1) MM alloc（payload[0]=1）→ 回复校验 err==0、VA==0x50000000、HPA==0x85600000
    la      s0, p1_msg3
    li      t0, 1
    sb      t0, 8(s0)
    li      a0, 2               # MM（well-known pid 2）
    mv      a1, s0
    li      a7, 3
    ecall
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    lwu     t0, 12(s1)          # payload[4..8] = Error
    bnez    t0, 22f
    ld      t0, 16(s1)          # payload[8..16] = 块 VA
    li      t1, 0x50000000
    bne     t0, t1, 22f
    ld      t0, 24(s1)          # payload[16..24] = 块 HPA
    li      t1, 0x85600000
    bne     t0, t1, 22f
    # 2) 真实映射硬证据：写魔数到块 VA 0x50000000 并读回（U=1 R|W 页直访）
    li      t0, 0x50000000
    li      t1, 0xD2A110C1
    sd      t1, 0(t0)
    ld      t2, 0(t0)
    bne     t1, t2, 22f
    la      t2, p1_str_mm_ok
    jal     ra, print_str
    j       23f
22:
    la      t2, p1_str_mm_bad
    jal     ra, print_str
    j       d2_abort
23:
    # 3) MM free（payload[0]=2、[4..12]=块 HPA）
    li      t0, 2
    sb      t0, 8(s0)
    li      t0, 0x85600000
    sd      t0, 12(s0)
    li      a0, 2
    mv      a1, s0
    li      a7, 3
    ecall
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    lwu     t0, 12(s1)
    bnez    t0, 24f
    la      t2, p1_str_free_ok
    jal     ra, print_str
    j       25f
24:
    la      t2, p1_str_free_bad
    jal     ra, print_str
    j       d2_abort
25:
    # 4) MM 再 alloc → 同一块（复用证据：HPA 仍 0x85600000）
    li      t0, 1
    sb      t0, 8(s0)
    li      a0, 2
    mv      a1, s0
    li      a7, 3
    ecall
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    lwu     t0, 12(s1)
    bnez    t0, 26f
    ld      t0, 24(s1)
    li      t1, 0x85600000
    bne     t0, t1, 26f
    la      t2, p1_str_reuse_ok
    jal     ra, print_str
    j       27f
26:
    la      t2, p1_str_reuse_bad
    jal     ra, print_str
    j       d2_abort
27:
    # 5) IPC-REG register（payload[0]=1、[4..8]=名字 "PM  "、[8..12]=pid 1）
    li      t0, 1
    sb      t0, 8(s0)
    li      t0, 0x20204D50
    sw      t0, 12(s0)
    li      t0, 1
    sw      t0, 16(s0)
    li      a0, 3               # IPC-REG（well-known pid 3）
    mv      a1, s0
    li      a7, 3
    ecall
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    lwu     t0, 12(s1)
    bnez    t0, 28f
    la      t2, p1_str_reg_ok
    jal     ra, print_str
    j       29f
28:
    la      t2, p1_str_reg_bad
    jal     ra, print_str
    j       d2_abort
29:
    # 6) lookup("PM  ") → 命中 pid 1
    li      t0, 2
    sb      t0, 8(s0)
    li      a0, 3
    mv      a1, s0
    li      a7, 3
    ecall
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    lwu     t0, 12(s1)
    bnez    t0, 30f
    ld      t0, 16(s1)          # payload[8..16] = pid
    li      t1, 1
    bne     t0, t1, 30f
    la      t2, p1_str_lookup_ok
    jal     ra, print_str
    j       31f
30:
    la      t2, p1_str_lookup_bad
    jal     ra, print_str
    j       d2_abort
31:
    # 7) lookup 未知名字（"????"）→ NotFound（err == 5；可见性语义）
    li      t0, 0x3F3F3F3F
    sw      t0, 12(s0)
    li      a0, 3
    mv      a1, s0
    li      a7, 3
    ecall
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    lwu     t0, 12(s1)
    li      t1, 5               # Error::NotFound
    bne     t0, t1, 32f
    la      t2, p1_str_notfound_ok
    jal     ra, print_str
    j       33f
32:
    la      t2, p1_str_notfound_bad
    jal     ra, print_str
    j       d2_abort
33:
    # 8) 预扩容触发：send 一条给 P2（slot 4；队列 count 12 ≥ 16/2 且池余量
    #    16 ≥ 16 → 内核 "pre-expanded: 16 -> 32 (threshold)"）
    li      a0, 4
    la      a1, p1_msg1
    li      a7, 3
    ecall
    la      t2, p1_str_preexpand
    jal     ra, print_str
    # 9) E6 回收重试（MM ping = payload[0]=3；尝试行由本进程打印，
    #    排空归因行由内核打印）。
    #    旧实现假设 17+1 条洪水原子、第 18 条必 QueueFull。D57 固件相位
    #    漂移下 MM 可在洪水中途获调度排空（本轮实测：tick 35 切入 MM
    #    后第 18 条变 Success → 误判 FAIL）。与 D1 同款：不假设跨进程
    #    时序。契约要证明的是「池耗尽 QueueFull → yield 排空 → Success
    #    → 再耗尽 → 再 Success」，不是恰好 17+1。
    #    s3 = 本轮洪水剩余次数；s4 = 外层重试（D2 此后不再用）。
    li      s4, 8
e6_a1_outer:
    li      s3, 32
e6_a1_send:
    li      t0, 3
    sb      t0, 8(s0)
    li      a0, 2
    mv      a1, s0
    li      a7, 3
    ecall
    li      t1, 2               # QueueFull
    beq     a0, t1, e6_a1_hit
    addi    s3, s3, -1
    bnez    s3, e6_a1_send
    li      a7, 2               # 洪水未见 QueueFull：MM 并发排空，yield 再灌
    ecall
    addi    s4, s4, -1
    bnez    s4, e6_a1_outer
    j       38f
e6_a1_hit:
    la      t2, p1_str_e6_a1
    jal     ra, print_str
    # ---- CORE-1 integer register canary ----
    # 复用 E6 在 QueueFull 后本来就必须执行的 yield，不额外插入调度事件。
    # 把 x1..x31 全部置为可区分值，并以故意不可用/非 ABI 对齐的 user sp
    # 进入 trap。内核必须先保存 user frame，再切 Thread-owned kernel stack；
    # yield 调度离开 P1 后仍须恢复同一 TrapFrame。这个 probe 比正式 ABI 对
    # a0..a3 的 preserved 要求更强，只证明当前 yield 路径的完整 frame 往返。
    la      s11, p1_canary_snapshot
    li      ra,  0x0101
    li      sp,  0x0202
    li      gp,  0x0303
    li      tp,  0x0404
    li      t0,  0x0505
    li      t1,  0x0606
    li      t2,  0x0707
    li      s0,  0x0808
    li      s1,  0x0909
    li      a0,  0x0a0a
    li      a1,  0x0b0b
    li      a2,  0x0c0c
    li      a3,  0x0d0d
    li      a4,  0x0e0e
    li      a5,  0x0f0f
    li      a6,  0x1010
    li      s2,  0x1212
    li      s3,  0x1313
    li      s4,  0x1414
    li      s5,  0x1515
    li      s6,  0x1616
    li      s7,  0x1717
    li      s8,  0x1818
    li      s9,  0x1919
    li      s10, 0x1a1a
    li      t3,  0x1c1c
    li      t4,  0x1d1d
    li      t5,  0x1e1e
    li      t6,  0x1f1f
    li      a7,  2               # x17 同时携带迁移期 yield 编号
    ecall

    # 在破坏任何待验值前，用唯一保留的 s11 base 保存全部 x1..x31。
    sd      ra,    0(s11)
    sd      sp,    8(s11)
    sd      gp,   16(s11)
    sd      tp,   24(s11)
    sd      t0,   32(s11)
    sd      t1,   40(s11)
    sd      t2,   48(s11)
    sd      s0,   56(s11)
    sd      s1,   64(s11)
    sd      a0,   72(s11)
    sd      a1,   80(s11)
    sd      a2,   88(s11)
    sd      a3,   96(s11)
    sd      a4,  104(s11)
    sd      a5,  112(s11)
    sd      a6,  120(s11)
    sd      a7,  128(s11)
    sd      s2,  136(s11)
    sd      s3,  144(s11)
    sd      s4,  152(s11)
    sd      s5,  160(s11)
    sd      s6,  168(s11)
    sd      s7,  176(s11)
    sd      s8,  184(s11)
    sd      s9,  192(s11)
    sd      s10, 200(s11)
    sd      s11, 208(s11)
    sd      t3,  216(s11)
    sd      t4,  224(s11)
    sd      t5,  232(s11)
    sd      t6,  240(s11)

    la      t0, p1_canary_snapshot
    .macro  p1_check_gpr offset, expected
    ld      t1, \offset(t0)
    li      t2, \expected
    bne     t1, t2, p1_canary_bad
    .endm
    p1_check_gpr   0, 0x0101
    p1_check_gpr   8, 0x0202
    p1_check_gpr  16, 0x0303
    p1_check_gpr  24, 0x0404
    p1_check_gpr  32, 0x0505
    p1_check_gpr  40, 0x0606
    p1_check_gpr  48, 0x0707
    p1_check_gpr  56, 0x0808
    p1_check_gpr  64, 0x0909
    p1_check_gpr  72, 0x0a0a
    p1_check_gpr  80, 0x0b0b
    p1_check_gpr  88, 0x0c0c
    p1_check_gpr  96, 0x0d0d
    p1_check_gpr 104, 0x0e0e
    p1_check_gpr 112, 0x0f0f
    p1_check_gpr 120, 0x1010
    p1_check_gpr 128, 2
    p1_check_gpr 136, 0x1212
    p1_check_gpr 144, 0x1313
    p1_check_gpr 152, 0x1414
    p1_check_gpr 160, 0x1515
    p1_check_gpr 168, 0x1616
    p1_check_gpr 176, 0x1717
    p1_check_gpr 184, 0x1818
    p1_check_gpr 192, 0x1919
    p1_check_gpr 200, 0x1a1a
    ld      t1, 208(t0)
    la      t2, p1_canary_snapshot
    bne     t1, t2, p1_canary_bad
    p1_check_gpr 216, 0x1c1c
    p1_check_gpr 224, 0x1d1d
    p1_check_gpr 232, 0x1e1e
    p1_check_gpr 240, 0x1f1f
    .purgem p1_check_gpr

    la      s0, p1_msg3          # canary 故意破坏 s0；恢复 E6 request buffer
    j       p1_canary_done
p1_canary_bad:
    la      t2, p1_str_canary_bad
    jal     ra, print_str
p1_canary_stop:
    li      a7, 2
    ecall
    j       p1_canary_stop
p1_canary_done:
    # 尝试 2：Success；若仍 QueueFull 则 MM 尚未排空，yield 再试
    li      s4, 8
e6_a2:
    li      t0, 3
    sb      t0, 8(s0)
    li      a0, 2
    mv      a1, s0
    li      a7, 3
    ecall
    beqz    a0, e6_a2_ok
    li      t1, 2
    bne     a0, t1, 38f
    li      a7, 2
    ecall
    addi    s4, s4, -1
    bnez    s4, e6_a2
    j       38f
e6_a2_ok:
    la      t2, p1_str_e6_a2
    jal     ra, print_str
    # 尝试 3：再灌到 QueueFull
    li      s4, 8
e6_a3_outer:
    li      s3, 32
e6_a3_send:
    li      t0, 3
    sb      t0, 8(s0)
    li      a0, 2
    mv      a1, s0
    li      a7, 3
    ecall
    li      t1, 2
    beq     a0, t1, e6_a3_hit
    addi    s3, s3, -1
    bnez    s3, e6_a3_send
    li      a7, 2
    ecall
    addi    s4, s4, -1
    bnez    s4, e6_a3_outer
    j       38f
e6_a3_hit:
    la      t2, p1_str_e6_a3
    jal     ra, print_str
    li      a7, 2
    ecall
    # 尝试 4：最终 Success
    li      s4, 8
e6_a4:
    li      t0, 3
    sb      t0, 8(s0)
    li      a0, 2
    mv      a1, s0
    li      a7, 3
    ecall
    beqz    a0, e6_a4_ok
    li      t1, 2
    bne     a0, t1, 38f
    li      a7, 2
    ecall
    addi    s4, s4, -1
    bnez    s4, e6_a4
    j       38f
e6_a4_ok:
    la      t2, p1_str_e6_a4
    jal     ra, print_str
    # 10) done → IPC-REG（打印 D2 OK 后 exit；内核终局 SRST shutdown）
    li      t0, 3
    sb      t0, 8(s0)
    li      a0, 3
    mv      a1, s0
    li      a7, 3
    ecall
    j       d2_spin
38:
    la      t2, p1_str_e6_bad
    jal     ra, print_str
d2_abort:
    la      t2, p1_str_d2_fail
    jal     ra, print_str
d2_spin:
    # ---- C1 交替打印循环（不回归）----
8:
    li      a7, 1
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      a0, '1'
    ecall
    li      t0, 5000000         # 长 spin：跨时间片的空转段
9:
    addi    t0, t0, -1
    bnez    t0, 9b
    j       8b

# ---- 打印 NUL 结尾字符串（t2 = 地址；破坏 t2/t3/a0/a7/ra；不用栈）----
print_str:
10:
    lbu     a0, 0(t2)
    beqz    a0, 11f
    li      a7, 1               # SYSCALL_PRINT
    ecall
    addi    t2, t2, 1
    j       10b
11:
    jr      ra

p1_msg1:
    .space  8                   # sender/recver（内核填写；Message 布局 offset 0/4）
    .word   0xC0DEC0DE          # payload[0..4]（offset 8；P2 校验魔数）
    .space  28                  # payload[4..32]
p1_msg2:
    .space  40                  # recv 回填缓冲（C2 前导）
p1_msg3:
    .space  40                  # D1 创建请求 / D2 MM+IPC-REG 请求（见文件头注释）
p1_msg4:
    .space  40                  # D1/D2 回复回填缓冲
p1_str_canary_bad:
    .asciz  "[P1] GPR31_BAD\n"
p1_str_reply_ok:
    .asciz  "[P1] PM reply OK: pid 5, err Success (real IPC service call)\n"
p1_str_reply_bad:
    .asciz  "[P1] PM reply FAIL (unexpected error/pid)\n"
p1_str_p3_ok:
    .asciz  "[P1] P3 message OK: magic 0xD1D1D1D1 (client-test -> P1)\n"
p1_str_p3_bad:
    .asciz  "[P1] P3 message FAIL (magic mismatch)\n"
p1_str_bye_ok:
    .asciz  "[P1] P3 bye received: magic 0xE6D3B7E5 (exit signal, pool freed)\n"
p1_str_bye_bad:
    .asciz  "[P1] P3 bye FAIL (magic mismatch)\n"
p1_str_mm_ok:
    .asciz  "[P1] MM alloc OK: VA 0x50000000 -> HPA 0x85600000, write/read magic 0xD2A110C1 verified (real map)\n"
p1_str_mm_bad:
    .asciz  "[P1] MM alloc FAIL (error/VA/HPA/magic mismatch)\n"
p1_str_free_ok:
    .asciz  "[P1] MM free OK: block 0x85600000 unmapped\n"
p1_str_free_bad:
    .asciz  "[P1] MM free FAIL (unexpected error)\n"
p1_str_reuse_ok:
    .asciz  "[P1] MM re-alloc OK: same block HPA 0x85600000 (address reuse)\n"
p1_str_reuse_bad:
    .asciz  "[P1] MM re-alloc FAIL (block not reused)\n"
p1_str_reg_ok:
    .asciz  "[P1] IPC-REG register OK: 'PM  ' -> pid 1\n"
p1_str_reg_bad:
    .asciz  "[P1] IPC-REG register FAIL\n"
p1_str_lookup_ok:
    .asciz  "[P1] IPC-REG lookup OK: 'PM  ' hit pid 1\n"
p1_str_lookup_bad:
    .asciz  "[P1] IPC-REG lookup FAIL (not hit pid 1)\n"
p1_str_notfound_ok:
    .asciz  "[P1] IPC-REG lookup unknown name -> NotFound (visibility semantics OK)\n"
p1_str_notfound_bad:
    .asciz  "[P1] IPC-REG lookup unknown name FAIL (expected err 5)\n"
p1_str_preexpand:
    .asciz  "[P1] E6 pre-expand trigger sent to P2 (kernel 'pre-expanded' log expected)\n"
p1_str_e6_a1:
    .asciz  "[P1] E6 retry attempt 1: QueueFull (pool exhausted)\n"
p1_str_e6_a2:
    .asciz  "[P1] E6 retry attempt 2: Success (GPR31_OK        )\n"
p1_str_e6_a3:
    .asciz  "[P1] E6 retry attempt 3: QueueFull (pool exhausted)\n"
p1_str_e6_a4:
    .asciz  "[P1] E6 retry attempt 4: Success (reclaim verified)\n"
p1_str_e6_bad:
    .asciz  "[P1] E6 retry FAIL (unexpected error)\n"
p1_str_d2_fail:
    .asciz  "[P1] D2 FAIL (see kernel/service logs)\n"
    .balign 8
p1_canary_snapshot:
    .space  248                 # x1..x31，按 (register - 1) * 8 索引
p1_end:
