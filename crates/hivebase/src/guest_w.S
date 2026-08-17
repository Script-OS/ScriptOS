# ScriptOS hivebase ws 探针（Task W1）：恒等映射动态 workspace 探针。
#
# 生命周期：syscall 12（workspace op 组）→ 内核 VS ecall a7=0x57533132
# 转发 HS → guest 表动态 create/destroy/restart（D28 职责在 HiveBase）。
# create 把本节 memcpy 到区域分配器的 2MiB 空闲区块（HPA = 区域起点、
# 2MiB 对齐），恒等 G 阶段映射下以 VS 模式执行（entry = region_start）。
# 约束与 guest_b.S/guest_f2b.S 相同：全 pc-relative、无绝对重定位、不用栈、
# .option norvc（sepc+4 恢复语义）。
#
# 探针行为（W2-FIX 2026-08-17 起）：**短 deadline + spin 循环，零 VSTIP
# 机制**——boot 行 → set_timer(rdtime + 20ms) ecall（HS 更新本 guest
# deadline + 轮转点）→ spin 等下一次 STIP 抢占 → 重复。
# 设计理由（W2-FIX 实测根因链，详见 Coder Result）：
# - W1 时代的「模式门控终止」（NORMAL 越界自杀）规避的「输入冻结」真因
#   = spin 探针（含 VSTI handler）的**远期 deadline** 恒占轮转的「干净
#   进入」槽（唯一无 pending VSTIP 的进入 = 内核 guest 的 VU 时间片来源）
#   → 内核 A/B 每次进入都带 pending VSTIP → 立即 set_timer 轮转 → VU
#   （shell）永无执行 → getchar 轮询停 → 串口输入链冻结（rotation trace
#   实证）。修复 = **片长 ≤ 内核片（50ms）**：本探针取 20ms，deadline 恒
#   为最小 → 每次 STIP 探针被注入 → 干净进入槽轮转回内核 guest。
# - **VSTI handler 机制整体移除**（stvec/vsie/SIE 一律不装）：实测
#   guest 侧 VSTIP 应答链在 QEMU 11 存在不可靠面——VS 级陷阱把
#   vsstatus.SIE 清 0 且把 vsie.VSTIE(0x40) 消费翻译为 STIE(0x20)；
#   探针 handler 不经 sret 返回（以 set_timer ecall 落入 HS 轮转离开），
#   不显式重开则下一次注入永不交付（僵尸：deadline 被 HS 置 MAX、saved
#   VSTIP 永挂）；显式重开（SIE+VSTIE + 清 sip bit5/6）实测 3 次应答后
#   仍落入无限重发循环（'12' marker 实证——pending 位在应答后仍存活，
#   软件记账经 putchar 陷阱的 saved/restore 每轮重建 pending）——QEMU 11
#   平台行为，非本文件可修（内核 guest 的 C1 应答路径经其自身 sret 恢复
#   SIE 不受此病；探针无 sret 路径）。移除 handler 后：注入的 pending
#   VSTIP 无使能位（vsie=0）→ 永不交付、无陷阱；本探针每次轮转访问的
#   set_timer ecall 由 HS 清除 CSR 位（trap.rs SET_TIMER 分支）→ pending
#   不残留（exit-save 实证 0）。
# - **spin 而非 WFI**（W2-FIX 打回后的终稿修正）：WFI 睡眠使 vCPU 停摆、
#   QEMU 11 的虚拟时钟停止推进 → 时钟驱动的 STIP 唤醒与 chardev 主循环
#   自愈全部停摆——'N' 实测 serial trace 在探针首个 WFI 后访问率自
#   ~600 行/s 塌缩至 ~2 行/s、输入链永久停顿（monitor 注入聚焦切换才
#   恢复——证据链见 Coder Result）。spin 保持 vCPU/虚拟时钟推进，STIP
#   每 20ms 正常抢占，轮转与输入链健康。CPU 燃烧可接受（探针语义）；
#   20ms 片已消除远期 deadline 饥饿（与「恒 spin」= W1 的 200ms 片不同，
#   后者才是干净进入槽饥饿的根因——diag-5 trace 实证 20ms spin 下内核
#   干净进入恢复）。
# - `ws create` 后 guest 保持 Running（status 可见）；「非交互式动态探针
#   不可 switch 为前台」的校验在 workspace.rs ws_switch（交互标志，不在
#   本文件）。
#
# ecall 约定：a7="TIME"(0x54494d45) + a6=0 set_timer(a0)（HS 更新本
# guest deadline + 轮转）。boot 行打印走 a7=1 SBI legacy console_putchar。

    .section .text.guest_w, "ax"
    .globl guest_w_start
    .globl guest_w_end
    .option norvc
guest_w_start:
    # ---- boot 证据行（一次）----
    la      t2, w_str_boot
    jal     ra, w_print
    # ---- 短 deadline + spin（零 VSTIP 机制，见头注释）----
w_sleep:
    rdtime  t0
    li      t1, 200000           # 20ms 片（≤ 内核片 50ms——干净进入槽轮转修复）
    add     t0, t0, t1
    mv      a0, t0
    li      a6, 0                # fid = 0（set_timer）
    li      a7, 0x54494d45       # EID "TIME"
    ecall                         # -> HS：更新本 guest deadline、清 hvip.VSTIP、
                                  #    重编程、轮转；本 guest 下次进入时从下一条继续
    j       w_sleep               # spin 等下一次 STIP 抢占（WFI 会停摆虚拟时钟——见头注释）

# ---- 打印 NUL 结尾字符串（t2 = 地址；破坏 t2/t3/a0/a7/ra；不用栈）----
w_print:
1:
    lbu     a0, 0(t2)
    beqz    a0, 2f
    li      a7, 1               # SBI legacy console_putchar
    ecall
    addi    t2, t2, 1
    j       1b
2:
    jr      ra

w_str_boot:
    .asciz  "[guest-W] ws probe boot: identity-mapped dynamic workspace (VS; 20ms deadline + spin, zero VSTIP machinery, W2-FIX)\n"
guest_w_end:
