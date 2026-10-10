# 旧网络服务 DMA 启动参数保留逐项复审（2026-10-04）

冻结基线 `da9d64c1f6f755c443e15b5454b65fb49496a34b`。按 [legacy-net-dma-state-retention](../../legacy-net-dma-state-retention/proposal.md) 的5项原task/design，核对工作树修正的状态初始化、首次virtio构造及切换拒绝路径。**原write-before-clear的P2已在当前工作字节中修正；2项同源原host回归、按真实crate配置构建RV64 service-net及3条strict通过。本轮未确认新缺陷。修正尚未提交，原task 1.4仍unchecked，没有 simulated-first→virtio 的guest成功证据。**本轮只交付独立审计、证据和导航，不修改原实现、原tasks或phase。

## 输入与执行

执行前冻结164项物理输入：150项源码/构建输入，来自sos-services及其7个本地path crate、Cargo配置/lock；另14项原change、相关镜像重叠项目、前轮网络报告和M1/NET-1文档。源码中的`service_net.rs`有未提交修正，`net_state.rs`及原test尚未跟踪；另外7项文档工作字节与HEAD不同，含原change4文档和其他聊天的M1/umbrella编辑。每条实际命令前后全部164项SHA均无漂移。此集合不声称覆盖完整macro/generated/compiler/registry源依赖。

`service_net.rs`工作SHA256为 `5593b167957698afcd1daf5adb68a980fd75e1b348320ccc1cfa317a9a97e9f7`；共享helper为 `9d3c9c048beb59009397483514194eca3147987ac84cd4410035e997e52c7783`，原test为 `bb941baf6756db48edfd09f226b29323f0d6f8c2cfbab78884ff6ca02cd1ec6b`。完整快照及tracked source patch已归档，未以当前dirty文件作为已提交实现。

使用explicit rustup stable rustc/rustdoc、独占target：先只构建当前net host rlib，再以rustc直接编译原 `crates/sos-services/tests/net_state.rs`。该test通过`#[path]`消费产品实际helper，不是本审计手写的缩减观察。实际执行2个唯一test、0失败。没有重复执行历史17/25/29项net库tests、原virtqueue观察、sos-services的26项lib tests或原owner的guest实验。

目标构建显式传入 `--config crates/sos-services/.cargo/config.toml`，使链接脚本、`--oformat=binary`和O2约束确实进入本轮命令，输出19,256字节的RV64平铺镜像。这里保留实际工件与SHA；没有将平铺镜像当ELF读头，也没有修改runner或加载进guest。共8条RC0命令：toolchain版本、host rlib build、原helper test link/run、configured RV64 build、原DMA/镜像重叠/umbrella三条strict。

## 按原 task/spec 核对

表中 service=`crates/sos-services/src/bin/service_net.rs`，helper=`src/net_state.rs`，virtio=`crates/net/src/virtio.rs`；行号取冻结物理源码。Atlas的helper incoming查询只返回seed focus内0 caller；实际source与Luna字面清单明确有生产/test调用，不能把这个局部空结果写成无consumer。

| ID | task/spec与接缝 | 实现及复验结论 |
|---|---|---|
| NR01 | task1.1；固定32B状态布局 | service:82–88的三个flag分别在word0/1/2，DMA低/高word3/4位于0x4042600c/10；helper清word0..7，即原半开32B区间。SIM_BUFS的16KiB结束于0x40426000，清零从其结束处开始，没有缩小原clear或越入回环缓冲。 |
| NR02 | task1.1/1.2；GO参数快照 | service:228–234将payload[8..16]两次u32读组合成HPA值，247调用共享helper；后续switch从同一STATE_DMA_HPA读回。目标及宿主都是64位，本轮不承诺32位平台的usize转换。 |
| NR03 | task1.2；先清后保存 | helper:4先执行8次u32 zero，再写word3/4。原test实际观察10次写、前8次完整清零、末两次低/高word及最终状态；HPA `0x1_2345_6000` 的高32位没有丢失。没有增加另一地址副本、registry或GO协议字段。 |
| NR04 | task1.2；flags及驱动构造顺序 | 清零完成后才simulated_boot，随后根据GO channel选择virtio，再存STATE_ACTIVE。helper测试的“flags全0”只描述helper返回点，不能当作完整rust_main最终flags；实际已构造驱动会设置各自ready。 |
| NR05 | task1.3；HPA基本边界 | helper:13拒绝0、非4KiB对齐以及HPA+DMA_MIN_SIZE−1溢出；地址验证纯计算，不访问该HPA/MMIO或构造queue。原test覆盖正常地址及近usize::MAX拒绝，不执行非法指针。 |
| NR06 | task1.3；legacy QueuePFN边界 | 原virtio的RX desc offset=0x1000、TX=0，RX是更高队列基址。helper检查RX基址的>>12可由u32表示，因此同一合法HPA的较低TX也可表示；最上界及加一页拒绝已在同源test执行。完整DMA span仍另经checked_add核算。 |
| NR07 | task1.3；descriptor地址来源 | virtio:385–411写PFN，427以后将HPA+RX_BUFS_OFF+slot*FRAME_BUF_SIZE拆成descriptor的低/高word；这些访问落在当前DMA_MIN_SIZE=0x82000内。此处静态producer/consumer核对，未读取实际guest descriptor或设备QueuePFN。 |
| NR08 | task1.3；初始virtio准入 | service:128在写VIRTIO_STATE、new、init之前执行同一验证；初始virtio的无效地址进入原visible PANIC/spin，未构造queue。初始simulated会保存地址，验证推迟到首次使用virtio，符合本项首次构造边界。 |
| NR09 | task1.3；首次switch拒绝及保留当前渠道 | service:549–576先处理no-op，再在virtio未ready时重建HPA并验证；失败回复CMD_SWITCH/ERR_DEVICE并return，位于virtio_boot及STATE_ACTIVE写之前。本轮静态支持该分支顺序，没有执行真实handle_switch。 |
| NR10 | task1.3；保留no-op/其他分支 | target==active仍成功no-op；simulated分支按原ready标志构造或复用；未知channel仍ERR_BAD_CHANNEL。已ready virtio不会因修正重复初始化。硬件init失败的旧PANIC行为未由本项改写，不能将地址拒绝扩称所有设备失败均可恢复。 |
| NR11 | task1.3；同源helper回归层级 | 两个原#[test]分别核初始化10写和6个地址控制，直接include产品helper并链接当前net rlib。它们不执行rust_main、服务IPC、真实设备、Channel::send/recv或首次切换；原owner的其他test收据保留为他方证据，不加总为本轮PASS。 |
| NR12 | task1.3；目标可构建及真实配置 | 本轮在workspace root显式加载crate config，固定O2及链接VA0x40000000的脚本、平铺输出；net_entry.S保持原固定W块栈/yield入口。target build证明编译接线，不证明映射/GO时序或guest可调度。 |
| NR13 | task1.4；现有PM场景覆盖 | PM:4773发CHANNEL_VIRTIO的H GO，现有H后来切simulated；demo net:1506发simulated后按原退出协议结束。两者都不满足本项“simulated-first→首次virtio”要求，旧8帧H结果不能挪作反向切换证据。 |
| NR14 | task1.4；失败启动债务独立保留 | 原owner收据描述隔离H反转实验在network运行前被kernel PT_LOAD/BSS与固定服务HPA冲突挡住；原[镜像重叠项目](../../legacy-boot-image-hpa-overlap/proposal.md)仍PROPOSED。本轮仅冻结其已有收据/合同，未重新执行或独立认证该guest日志；1.4未通过这一事实明确。 |
| NR15 | task1.4；所需guest出口 | 仍需同一次实际simulated-first→virtio执行，核GO HPA、首RX descriptor地址、真实QueuePFN及8帧echo。修复镜像契约后再跑或完成完整隔离harness，均不能用绕开QEMU overlap检查而继续BSS覆盖的路径代签。本轮0 QEMU/0流量/0signing。 |
| NR16 | task1.5；strict与原任务事实 | DMA项目、镜像重叠项目及umbrella strict均RC0；DMA原tasks已有4勾，1.4未勾，源码/原docs未提交。审计导航据此写“未提交工作树修正已复验，guest门待补”，不关闭change或代改原task。 |
| NR17 | 相邻NET-1/旧runtime职责 | 当前net crate字节与HEAD相同；4d publication/fence修复不在本轮改动，未重跑其29项原库tests。旧固定VA/Message/PID、DMA/device authority与退出协议仍归NET-1/DEV/C7原边界；此次地址保存不把network接入正式M1，也不成为登录、shell、app/deps实现。 |
| NR18 | task1.4/1.5；可复核交付与磁盘 | 164输入、tracked patch、实际8命令原stdout/stderr、2测试census、rlib/helper/bin SHA及平铺service镜像完整保全；归档核验后只清本轮独占Cargo target和host test executable。他方/tmp缓存或工作树不清理，整个OS审计继续。 |

私有IPC接缝亦静态核对：网络handlers处理时没有像VFS `handle_fs(&Message)`那样通过其调用栈再次进入接收/批准wait；network shutdown从dispatch直接调用无Message参数的wait，晚到handler只同步send reply，REPLY与RECV地址分开。此限定观察不证明整个旧网络借用模型或D90 DeviceStop关闭，也不复用[私有VFS借用提案](../../legacy-vfs-request-borrow-lifetime/proposal.md)另造一个重复网络问题。

## 交付及限制

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/net-dma-retention-20261004/manifest.json)包含冻结输入、Luna字面清单、原命令日志、工件、scope、cleanup与publication。定位中不存在的Makefile和/tmp候选记录为只读定位结果；未尝试修复主线boot或修改网络场景。原owner曾在Cargo integration test路径遇到裸机bin宿主构建错误，本轮没有重做该失败尝试，使用原同源test直接rustc路径，真实命令/边界清晰保留。

本轮无新confirmed finding，不新增OpenSpec实体或产品改动。当前可以支持的是未提交修正的局部合同与可复现host/target构建；guest gate尚缺，不能替代整机、NET-1、M1或普通应用运行验收。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/net-dma-retention-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/net-dma-retention-20261004/verify.py --current
```

verifier只核归档和当前输入漂移，不构建或运行guest。
