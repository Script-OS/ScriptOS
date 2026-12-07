# ScriptOS HiveBase 动态并行计算 Workspace 载荷（VS 模式恒等 G 阶段映射）。
#
# 由副核（Hart 1+，单核回退时为主核）在独立 G 阶段 `hgatp` 页表下并发执行：
# 1. 轮询 HS 受控跨 Workspace 邮箱通道（`WS_OP_CHAN_RECV = 11`）；
# 2. 若收到来自其它 Workspace 的消息帧，读取首字并在 VS 态构造 `"ok:<payload>"` 应答帧回发源 Workspace；
# 3. 经 `SBI_EID_TIME` (`set_timer`) 协作让出当前微时间片，保持多计算 Workspace 公平轮转与零串口噪声。

    .section .text.guest_w, "ax"
    .globl guest_w_start
    .globl guest_w_end
    .option norvc
guest_w_start:
w_loop:
    # 1. 非阻塞轮询本 Workspace 接收邮箱（op = 11, chunk = 0）
    li      a0, 11
    li      a1, 0
    li      a2, 0
    li      a7, 0x57533132       # ECALL_WS_OPS ("WS12")
    ecall
    bnez    a0, w_yield          # NoData / Error -> 协作让出时间片

    # 2. 命中消息帧：s2 = src_ws (a1 & 0xff)，读取首 8 字节载荷（chunk = 1）
    andi    s2, a1, 0xff
    li      a0, 11
    li      a1, 1
    li      a2, 0
    li      a7, 0x57533132
    ecall

    # 3. 组装 8 字节应答帧 "ok:" + 请求前 5 字节并经受控通道发回 src_ws（op = 10）
    slli    t3, a1, 24
    li      t4, 0x003a6b6f       # "ok:" 小端
    or      a2, t3, t4
    li      t4, 0x01080000       # commit(bit24)=1 | chunk_len(8)<<16 | chunk_idx(0)<<8
    or      a1, s2, t4
    li      a0, 10               # WS_OP_CHAN_SEND
    li      a7, 0x57533132
    ecall
    j       w_loop

w_yield:
    rdtime  t0
    li      t1, 200000           # 20ms 时间片上限
    add     a0, t0, t1
    li      a6, 0                # SBI_FID_SET_TIMER
    li      a7, 0x54494d45       # SBI_EID_TIME ("TIME")
    ecall
    j       w_loop
guest_w_end:
