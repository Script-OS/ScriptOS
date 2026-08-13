# ScriptOS hivebase guest C（Task B2）：G 阶段越界探针。
#
# 打印 'C','1','2','3' 后从 GPA 0x85000000 执行一次 load：
# 该地址在 RAM 内（0x80000000..0x90000000）但不在 C 的 G 阶段映射里
# （C 区域由分配器分配，映射只覆盖自身区域），期望 VS→HS trap scause=21
# （load guest-page fault），由 HS 显式分类为越界并终止 C。
#
# 约束与 guest_a.S/guest_b.S 相同：全 pc-relative、不用栈、HS memcpy 装载。

    .section .text.guest_c, "ax"
    .globl guest_c_start
    .globl guest_c_end
guest_c_start:
    li      a7, 1
    li      a0, 'C'
    ecall
    li      a0, '1'
    ecall
    li      a0, '2'
    ecall
    li      a0, '3'
    ecall
    # 构造规范地址 0x0000000085000000（bit31=1，li 的 signed 语义会产生
    # 符号扩展值 0xffffffff85000000，故用 lui+slli+srli 三步构造，
    # 使 HS 侧 stval/htval 诊断打印干净的 0x85000000）
    lui     t0, 0x85000
    slli    t0, t0, 32
    srli    t0, t0, 32
    ld      t1, 0(t0)          # 期望 scause=21（load guest-page fault）
guest_c_end:
    j       .                   # 不应到达（HS 捕获后标记 Dead）
