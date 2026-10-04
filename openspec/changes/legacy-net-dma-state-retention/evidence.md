# legacy service-net DMA 状态保留证据

## 修改范围

- `crates/sos-services/src/bin/service_net.rs`：GO 参数接收后调用同源状态初始化 helper；先清固定块 `0x40426000..0x40426020` 的 8 个 u32 word，再写 `STATE_DMA_HPA`（word 3/4）。virtio boot 前验证 DMA HPA；切换到 virtio 时无效地址返回 `ERR_DEVICE`，不构造驱动/准备 queue。没有改 IPC wire、PM 启动顺序或正式网络接线。
- `crates/sos-services/src/net_state.rs`：服务私有 helper，实现上述初始化写序与 legacy DMA HPA 检查。
- `crates/sos-services/tests/net_state.rs`：同源 host 回归，预置脏状态并检查先清后存、HPA 高低 word 原样保留；覆盖有效页对齐地址、零地址、未对齐、QueuePFN 超界及区间加法溢出。

## 首轮验证（镜像布局修复前）

- `cargo test --offline -p net --lib`：通过，25 passed。
- `cargo test --offline -p sos-services --lib`：通过，26 passed。
- `rustc --test crates/sos-services/tests/net_state.rs -L dependency=/tmp/scriptos-net-dma-retention-target/debug/deps --extern net=<同 target 下 net rlib>`：通过，2 passed。测试编译并调用与 service_net 共用的实际 helper。
- `RUSTC=<stable rustc> CARGO_TARGET_DIR=/tmp/scriptos-net-dma-retention-target CARGO_INCREMENTAL=0 <stable cargo> build --release --offline --target riscv64gc-unknown-none-elf -p sos-services --bin service-net`：通过，RISC-V release binary 编译成功。stable target 组件先前缺失，`rustup target add --toolchain stable riscv64gc-unknown-none-elf` 后可用。
- 曾尝试 `cargo test --offline -p sos-services --test net_state`；Cargo 同时编译该 package 的裸机 bin test targets，宿主构建因 `no_std/no_main`、RISC-V 专用 API/allocator 报错。故通过 rustc 单独运行共享 helper 的 host harness；此限制不影响 RISC-V release build。
- 重新盘点后确认 `/opt/homebrew/bin/qemu-system-riscv64` 可用；仓库根 `target/riscv64gc-unknown-none-elf/release/boot`、`service-net`、`service-pm` 都不存在，`crates/boot/target/fw/rustsbi-prototyper.bin` 固件存在。执行 `./run.sh`（`crates/boot`）在 preflight 以退出码 1 结束，报告缺少 boot ELF；脚本后续还要求完整 kernel/PM/service/client 镜像集。
- 当前无需改正式启动流程即可运行的入口只有标准 `run.sh`，但它的 H 场景是 virtio-first→simulated；`demo net` 是 simulated-first 后直接 shutdown。仓库没有网络专用 QEMU 启动脚本/PM 场景入口，故现有 runner 无法完成目标 guest 验证。
- 按上述方案创建独立源码副本 `/tmp/scriptos-net-dma-guest-src`，复制当前 change 的 `service_net.rs`/`net_state.rs`，仅在副本临时反转 H 两轮（GO simulated，首轮结束后 CMD_SWITCH virtio），并加 guest-only 诊断行读取 RX descriptor 0 地址和 virtio RX QueuePFN。使用独立 target 完整构建 boot、kernel、sos-services 全部 bins、apps 35 个命令镜像及 host `fatimg`；构建成功，runner 也完成 FAT 镜像装配。
- 第一次真实 runner 尝试：`./run.sh` 启动 QEMU 后立即报 ROM region overlap：kernel ELF PT_LOAD segment 2 `[0x8509e000, 0x855e5030)` 与 loader 的 `service-mm` `[0x85200000, 0x85203040)` 重叠，QEMU exit 1。`llvm-readelf -lW` 确认 kernel 该段 `MemSiz=0x547030`，覆盖 service-mm 固定装载地址。
- 为继续诊断，仅在副本临时将 kernel ELF 转成平铺镜像供 QEMU loader，避开 QEMU 静态重叠拒绝后重新运行。Guest 进入 kernel，但 `crates/sos-kernel/src/entry.S` 在 `rust_main` 前清 `[__bss_start,__bss_end)`；该范围与已装入的 service-mm/service-ipc-reg 地址重叠，日志显示两服务在 `0x40000000` 入口触发 `scause=2`，PM 收到 pid 2 exit request 后系统只持续 timer ticks，runner 的 60s 兜底终止。`net_echo.py` 全程未接到 QEMU，service-net/H 场景以及临时诊断行均未运行。
- 当时的阻断不是缺工具或未构建：真实 boot 链的 kernel 静态占用/BSS 清零与 service 固定 HPA 布局冲突，先破坏服务镜像。此项在 `f571914b` 修复后按下节重新运行；本条是历史失败证据，不再表示当前 gate 状态。
- `openspec validate legacy-net-dma-state-retention --strict`：通过，change valid。
- `git diff --check` 与 helper/test 的 `rustfmt --check`：通过。
- 专用 target `/tmp/scriptos-net-dma-retention-target` 在验证结束后执行清理并确认不存在。

## 布局修复后复验（2026-10-04）

- 冻结原未提交实现：`service_net.rs` 的二进制diff SHA-256 `09285a8cdf581dc84232270dec0a7679532aaa2611d85a71bf187487e8ad126b`，`net_state.rs` SHA-256 `9d3c9c048beb59009397483514194eca3147987ac84cd4410035e997e52c7783`，host test SHA-256 `bb941baf6756db48edfd09f226b29323f0d6f8c2cfbab78884ff6ca02cd1ec6b`。隔离工作树从 `82821d3d` 出发，仅应用这些DMA源码与测试；主仓其他未提交文件未纳入。
- 独立target重新执行`cargo test -p net --lib --locked --offline`：29/29；`cargo test -p sos-services --lib --locked --offline`：28/28；单独`rustc --test`执行同源`net_state`：2/2。RV64 release完整构建kernel、全部service/app、boot及host `fatimg`通过。
- 只在隔离副本将H GO改为simulated、首轮后CMD_SWITCH改为virtio，交换PM两轮吞吐记账与标签；net服务在virtio初始化后临时读取QueueSel 0的设备QueuePFN和DMA descriptor 0；QEMU socket/helper端口临时改为18003以隔离并行测试。产品PM、runner、net驱动的这些临时诊断/顺序改动均未提交。
- 真实QEMU：服务GO收到channel 2和DMA HPA `0x86000000`；首轮simulated完成8×1024字节byte-exact，吞吐3321bps；首次CMD_SWITCH到virtio时，RX descriptor HPA=`0x86001000`，设备实际QueuePFN=`0x86001`=预期，descriptor 0地址=`0x86002000`=`GO HPA+RX_BUFS_OFF`。第二轮virtio完成8×1024字节byte-exact，吞吐40350bps，宿主helper回显恰8帧；PM确认两轮结果和virtio>simulated，出现`H OK`，A/B双SRST后出现`F2 OK`，无PANIC。对日志的这些锚点与DMA数值独立断言通过。
- 标准`run.sh`最后返回1，因为它固定期待产品顺序的`CMD_SWITCH -> channel 2`；本次诊断故意反转为channel 1，故不把脚本退出码写成完整VERIFY通过。第二条RESULT日志与timer输出交织，但PM确实记录virtio轮的8帧和指标，`H OK`收口；这与设备几何及helper帧数相互印证。
- OpenSpec strict、限定diff及源码格式检查通过；本轮隔离工作树和专用target在证据读取后清理。

## 证据等级与边界

host测试证明共享helper的状态写序和地址边界；RISC-V release build证明目标代码可编译。隔离guest已补足反向首次切换的真实GO HPA/descriptor/QueuePFN及8帧echo证据，但临时反转不改变产品标准H顺序，也不代签完整runner、正式网络启动或NET-1/M1。
