# ScriptOS sos-kernel 进程 P1（Task C2 前导 + Task D1 服务客户端）。
#
# 约束：PIC（无绝对重定位）、不用栈（print_str 仅用 ra）、纯寄存器 + ecall；
# 内核复制到用户 HPA（0x86800000），在 VU 模式经独立 Sv39 根（VA 0x40000000，
# U=1）执行。D1 起 P1 持独立根页表（E5），VA 不变。
#
# syscall 编号与 Message 布局按 shared/ 契约硬编码（D31 固化 1-4；D1 追加 5-8）：
#   a7=1 print（a0=字符）
#   a7=3 ipc_send（a0=recver pid、a1=消息指针；a0 返回 Error）
#   a7=4 ipc_recv（a0=消息指针；空队列 → Blocked，唤醒后 a0=Success 且
#       缓冲区已回填）
#   Message：sender@0、recver@4、payload@8（共 40 字节；见 shared::Message）
#
# 进程槽（proc.rs）：P1=0、PM（service-pm）=1（well-known pid 1，D33）、
# P2=2、P3=3 —— 故 C2 的「发给 pid 1（P2）」改为 pid 2，证据文字不回归。
#
# C2 前导（D1 弹性队列下）：send ×16 到 P2（第 5 条触发扩容 4→8、第 9 条
# 8→16，内核 grow 日志）→ 第 17 条池耗尽 QueueFull → send pid 999
# InvalidPid → recv（空 → Blocked）→ 被 P2 回发唤醒 → 校验 0xC1C1C1C1
# → 'K'（OK）/'X'（FAIL）。
# D1 阶段（真实 IPC 服务调用，D33）：构建创建请求 → send 到 PM → recv 回复
# （校验 Error==Success 且 pid==3）→ recv P3 消息（校验 0xD1D1D1D1）
# → send done 给 PM → C1 交替打印循环。
# 请求/回复布局（与 sos-services/src/lib.rs 协议常量互指）：
#   请求 payload[0]=命令 1（创建）、[4..8]=镜像大小 u32 LE、
#   [8..16]=镜像 HPA u64 LE（client-test @ 0x86E00000）、[16..24]=目标 VA u64 LE
#   回复 payload[0]=命令 1、[4..8]=Error u32 LE、[8..16]=新 pid u64 LE

    .section .text.p1, "ax"
    .globl p1_start
    .globl p1_end
    .option norvc            # 保证 4 字节指令、sepc+4 语义正确
p1_start:
    # ---- C2 前导：send ×16 到 P2（pid 2；弹性扩容证据见内核日志）----
    li      s0, 0
1:
    li      a0, 2               # recver pid = P2（D1：PM 占 well-known pid 1）
    la      a1, p1_msg1         # 消息指针（pc-relative）
    li      a7, 3               # SYSCALL_IPC_SEND
    ecall
    addi    s0, s0, 1
    li      t0, 16
    blt     s0, t0, 1b
    # ---- 第 17 条 send → QueueFull（队列 16/16、池余量不足翻倍 → 内核证据行）----
    li      a0, 2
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
    # ---- recv 回复（PM 处理期间 Blocked；回复投递时唤醒并回填 p1_msg4）----
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    # ---- 校验回复：payload[4..8] = Error（0 = Success）、[8..16] = pid（3）
    #      （Message 偏移 = payload 偏移 + 8）----
    lwu     t0, 12(s1)
    bnez    t0, 4f
    ld      t0, 16(s1)
    li      t1, 3
    bne     t0, t1, 4f
    la      t2, p1_str_reply_ok
    jal     ra, print_str
    j       5f
4:
    la      t2, p1_str_reply_bad
    jal     ra, print_str
5:
    # ---- recv P3 消息（P3 发送前 Blocked；投递时唤醒并回填 p1_msg4）----
    la      s1, p1_msg4
    mv      a0, s1
    li      a7, 4
    ecall
    lwu     t0, 8(s1)           # payload[0..4] = P3 魔数 0xD1D1D1D1
    li      t1, 0xD1D1D1D1
    bne     t0, t1, 6f
    la      t2, p1_str_p3_ok
    jal     ra, print_str
    j       7f
6:
    la      t2, p1_str_p3_bad
    jal     ra, print_str
7:
    # ---- done → PM（PM 打印 D1 OK 后 process_exit；内核终局关机）----
    li      t0, 2
    sb      t0, 8(s1)           # payload[0] = 命令 2（done）
    li      a0, 1
    mv      a1, s1
    li      a7, 3
    ecall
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
    .space  40                  # D1 创建请求（布局见文件头注释）
p1_msg4:
    .space  40                  # D1 回复/P3 消息回填缓冲
p1_str_reply_ok:
    .asciz  "[P1] PM reply OK: pid 3, err Success (real IPC service call)\n"
p1_str_reply_bad:
    .asciz  "[P1] PM reply FAIL (unexpected error/pid)\n"
p1_str_p3_ok:
    .asciz  "[P1] P3 message OK: magic 0xD1D1D1D1 (client-test -> P1)\n"
p1_str_p3_bad:
    .asciz  "[P1] P3 message FAIL (magic mismatch)\n"
p1_end:
