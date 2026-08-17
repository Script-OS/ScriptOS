# ScriptOS hivebase guest B2（Task F2）：双 guest 轮转 + 跨 guest 只读共享的第二
# guest 探针（D44）。约束：全 pc-relative、无绝对重定位、不用栈（print 仅用 ra）、
# .option norvc 保证 sepc+4 恢复语义。
#
# 运行形态：hivebase 把本节 memcpy 到 B 区域 HPA 0x87E00000；B2 的 hgatp 把 GPA
# 0x85000000..0x87000000 偏移映射到 HPA 0x87000000..0x89000000（offset 0x02000000），
# 故本探针以 GPA 0x85E00000 在 VS 模式执行——「同一链接 GPA、不同 HPA」的偏移映射
# 行为证据（若 B2 的 hgatp 是恒等映射，GPA 0x85E00000 会执行 A 区 MM 池的零页 →
# 非法指令即死）。共享包 cache 区映射（W2 A1 起）：GPA 0x89000000..0x89200000 →
# B-clone（0x8E000000，R|X；word0/word1 与公共内容一致——run.sh 复制 SOSC 数据块
# + 模式字节 'N'），0x89200000..0x8A000000 恒等 R|X（只读）。公共内容由 QEMU loader
# 装配期载入（run.sh 生成 "SOSC0001..."；word0="SOSC"=0x43534f53、word1="0001"=
# 0x31303030，与 hivebase lib.rs 常量及 run.sh 判定互指）。**F2 判定等价迁移
# （架构裁决 A1，2026-08-16）**：B 的 word0 校验指向 B-clone——内容一致，
# 校验行文案同步（"-> HPA 0x8E000000 (B-clone)"），迁移说明入档（PLAN Task W）。
#
# 场景（轻量）：装 VS 定时器 handler → 打印 boot 行 → 读共享区校验打印 →
# set_timer 武装 B2 的 per-guest deadline（HS 记录、重编程 mtimecmp=min、轮转回
# kernel guest）→ 第二轮经 VSTIP 进入（B2 的 deadline 在 kernel guest 运行期间
# 到期 → HS 定向注入 → 轮转回 B2 交付）→ 越界读 GPA 0x8A000000（cache 区之后，
# B2 hgatp 未映射）→ G 阶段 load fault（scause=21）→ 仅 B2 终止（隔离负向），
# kernel guest 继续其 F1 链。
#
# ecall 约定：a7=1 SBI legacy console_putchar(a0)（VS ecall → HS → M 转发）；
# a7="TIME"(0x54494d45) + a6=0 set_timer(a0)（HS 更新 B2 deadline + 轮转）。

    .section .text.guest_f2b, "ax"
    .globl guest_f2b_start
    .globl guest_f2b_end
    .option norvc
guest_f2b_start:
    # VS 级定时器中断 handler（hideleg bit6 -> VS；vscause = 5）
    la      t0, f2b_vsti
    csrw    stvec, t0
    li      t0, 0x40            # vsie.VSTIE（bit6，csrsi 5 位立即数放不下）
    csrs    sie, t0
    csrsi   sstatus, 0x2        # vsstatus.SIE = 1（bit1，立即数形式可用）
    # ---- boot 证据行 ----
    la      t2, f2b_str_boot
    jal     ra, f2b_print
    # ---- 共享包 cache 校验（GPA 0x89000000，B2 hgatp 恒等 R|X）----
    lui     t0, 0x89000
    slli    t0, t0, 32
    srli    t0, t0, 32          # 规范地址 0x89000000（bit31=1，li 会符号扩展）
    lwu     t3, 0(t0)
    lwu     t4, 4(t0)
    li      t5, 0x43534f53      # "SOSC" LE
    bne     t3, t5, f2b_cache_bad
    li      t5, 0x31303030      # "0001" LE
    bne     t4, t5, f2b_cache_bad
    la      t2, f2b_str_cache_ok
    jal     ra, f2b_print
    j       f2b_arm
f2b_cache_bad:
    la      t2, f2b_str_cache_bad
    jal     ra, f2b_print
f2b_arm:
    # ---- 武装 B2 的 per-guest 定时器（HS 记录 deadline，轮转回 kernel guest）----
    rdtime  t0
    li      t1, 100000          # B2 时间片 100k ticks（10ms；kernel 片 500k）
    add     t0, t0, t1
    mv      a0, t0
    li      a6, 0               # fid = 0（set_timer）
    li      a7, 0x54494d45      # EID "TIME"
    ecall                        # -> HS：更新 B2 deadline、重编程、轮转
f2b_spin:
    j       f2b_spin            # 等 VSTIP（轮转回 B2 时立即交付）
f2b_vsti:
    # VSTIP 应答：VS 写 sip.VSTIP=0 -> 硬件清 hvip.VSTIP（C1 同机制，内核亦用）
    csrr    t0, sip
    andi    t0, t0, -65         # 清 bit6（0xffffffbf）
    csrw    sip, t0
    # ---- 第二轮：per-guest 定时器证据 + 越界负向 ----
    la      t2, f2b_str_round2
    jal     ra, f2b_print
    lui     t0, 0x8A000
    slli    t0, t0, 32
    srli    t0, t0, 32          # 规范地址 0x8A000000（cache 区之后，未映射）
    ld      t1, 0(t0)           # 期望 scause=21（load guest-page fault）-> 仅 B2 死
    j       .                   # 不应到达（HS 遏制后不再恢复）；防御性停机

# ---- 打印 NUL 结尾字符串（t2 = 地址；破坏 t2/t3/a0/a7/ra；不用栈）----
f2b_print:
1:
    lbu     a0, 0(t2)
    beqz    a0, 2f
    li      a7, 1               # SBI legacy console_putchar
    ecall
    addi    t2, t2, 1
    j       1b
2:
    jr      ra

f2b_str_boot:
    .asciz  "[guest-B2] boot: offset-mapped VS guest (GPA 0x85E00000 -> HPA 0x87E00000, hgatp offset 0x02000000), VS timer handler installed\n"
f2b_str_cache_ok:
    .asciz  "[guest-B2] shared cache verify: GPA 0x89000000 -> HPA 0x8E000000 (B-clone), word0=0x43534f53 word1=0x31303030 (R|X) OK\n"
f2b_str_cache_bad:
    .asciz  "[guest-B2] shared cache verify FAILED (magic mismatch)\n"
f2b_str_round2:
    .asciz  "[guest-B2] VSTI round 2: per-guest timer delivered (B2 deadline expired while guest kernel ran) -> out-of-bounds probe\n"
guest_f2b_end:
