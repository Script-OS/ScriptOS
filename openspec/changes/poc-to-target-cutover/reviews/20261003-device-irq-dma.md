# 2026-10-03 Device、IRQ 与 DMA 逐项审计

源码基线 `6625cc724f587197aeebc5c8a54e7fbafb883ac5`，按 DEV-1、tasks 2.1/2.2/2.3/2.4、Device §3–8、D121/D124 与 IRQ §2.24.7.1 核对22项。确认一个实现合同缺口：**DMA binding key 没有在整个 Device generation 内约束**，已立 [`dma-binding-key-generation-integrity`](../../dma-binding-key-generation-integrity/proposal.md)，PROPOSED、未实施。IRQ 正文遗漏已选定的 readiness preemption，属于上一轮同因，补入 [`scheduler-readiness-preemption-contract`](../../scheduler-readiness-preemption-contract/proposal.md)，不重复立项。

本轮通过73项既有主线 host tests，加1项独立错误现状观察；HiveBase RV64 cross check 通过。53项 HiveBase 测试声明没有执行，不能并入通过数量。原始编译失败、工具链重试和输出解析更正均保存。没有修改主线 Rust、测试、ABI、预算、权威正文或原任务勾选，也没有重跑签名/QEMU。

| ID | task/spec 不变量 | 实现证据与边界 |
|---|---|---|
| D01 | phase exit 与 DEV-1/普通用户完成门分开 | 当前 phase owner 仍为 C5 DESIGN GATE/APPLY NOT OPEN；C3 七根/C4 十一根 exit 保留，DEV-1 的全平台资源及普通 workspace gate 仍独立。tasks 2.2 等是已有验收记录，本轮不重新勾选或宣称 C5 登录、shell、普通 `/app`/`/deps` 完成。 |
| D02 | D121 一次 inventory 后才发放 exact lease | HiveBase `device.rs:3230` lease 准入消费已有 physical spec/owner、generation/workspace 与 operation，Native 不自报 DTB/source。审计这里的 lease 消费边，不重新证明 DTB parser、全部 RAM ranges、enabled hart online 或 C6 资源矩阵；不能由单个 lease 成功推出 DEV-1 全部 VERIFIED。 |
| D03 | Device 是 exact driver-local capability | kernel binding 连接 driver/workspace/AS/lease epoch；Native 路由查当前 HandleTable、grant/revocation 与 lifecycle。既有 tests 覆盖错误 caller/window、transferable grant、cross generation 等拒绝。Device right、Buffer.BindDma 与裸地址/物理 grant 的职责分开。 |
| D04 | tasks 2.1 的 boot activation local tail 在首个 HS effect 前固定 | kernel `device.rs:2911/:2955` 预检/提交 WaitSource；BootReserved object 保持原身份与 reservation，失败/回复不确定由同一 owner 恢复。既有 reservation、malformed grant、activation rollback tests 通过。没有新 WaitSource 容量故障的 guest 复验，保留原 task 证据等级。 |
| D05 | MMIO 是 Device/AS/layout/HS 四权威联合事务 | `device_gateway.rs:3721` 在 HS prepare 前做 Device attachment、AS mapping 与 operation 固化；HS commit 后校验 grant，再进入不可失败的 VS/attachment 发布。`:3917` 逆序 close 保留 HS 失败 journal。四权威 map/retry/close 与 malformed GPA fixtures 通过；host scalar/PTE fixture 不是实际 CSR/TLB。 |
| D06 | MMIO mapping key 在整个 Device generation 单调且 Released 不复活 | `device.rs:3489` 先匹配 exact Prepared/Live/Released 与冲突，`:3574/:3599` 检查并推进 Device record 的 mapping floor。Released tombstone 与 slot generation 防止旧 key 重新创建。Native mapping-key test 通过；这份 MMIO 状态不会自动覆盖 DMA binding key。 |
| D07 | DMA pin 必须 live-resolve，不能信任 descriptor 自报 | `DmaPinAuthority` 对 receipt/backing、MM generation、custodian、workspace、security class 和 page set 做 exact checks；Native descriptor 的 BufferHandle 从当前表解析 MM-backed window，immutable control snapshot 不拥有 BindDma。pin publication/recovery、security class、malformed grant tests 通过。MM request-id 另一个已知缺口仍归原提案。 |
| D08 | DMA 的方向/window、one-pin/one-use、no-IOMMU bounce 独立成立 | `device.rs:1617` 及 `:3807` 检查 live pin、nonzero/page-aligned checked window、方向与 exact custodian；NoIommuBounce 只接受 DriverPrivateBounce。既有 wrong-right/direction/window、IOMMU custody、reverse-order tests 通过。pin 是一个 Device use 的 owner，binding key 不能变成授权依据。 |
| D09 | §3.3 的 binding key 约束域是整个 Device generation | **确认缺口。** `DeviceRecord:2256` 仅存 MMIO floor；pin-use 只比较当前 pin，`prepare_dma:3897` 只匹配相同 pin 的 attachment。Native Binding journal 只锁定未完成 operation，HS 没有 VU key。隔离观察在 first key55 已成功后，用第二 live pin 使 key55、key54 各自预留不同 attachment。应拒绝同 key 身份漂移和更低的新 key；独立立项，主线未修。未执行第二次 HS bind，也未观察 terminal 后旧 key 的实际重放。 |
| D10 | exact DMA map/reply-loss 恢复不得重复 pin/binding/operation | `device_gateway.rs:3506` 保留 Prepared attachment + pin-use + operation；AlreadyCommitted 重查 exact Live 事实。Native first-bind/reply-loss、uncertain transport/reconstruction 和 terminal abort tests 通过。D09 指不同 pin 的全代 key 域，不能把本条 exact 同 pin 成功重试当作缺口已覆盖。 |
| D11 | DMA 解绑必须先 quiesce，再 unmap/release，最后本地 detach/unpin | `device.rs:4253` 绑定 quiesce tuple 和严格更新的 unmap operation；gateway `:3668` 先完整本地预检，校验 HS receipt 并 release 后，才不可失败提交 attachment/pin-use detach。pin unpin 拒绝 prepared/attached use，保留 BackingDetached tombstone。既有 reverse-order 和 release-retry tests 通过，未新测实际设备 reset 或写入 fence。 |
| D12 | IRQ claim 属于 HS route/lease/epoch，读取 claim register 前完成预检 | HiveBase `device.rs:3552` 做候选容量、route/source identity、无 pending 与非 Terminal sequence 预检；`:3671` 才调用 backend claim/mask，后续记录 exact claim；`:3740` 优先返回 Delivered 供 reply-loss 重试。这里是源码核对及 cross 编译，相关 HiveBase host 声明因平台编译阻挡未执行。 |
| D13 | Device pending→Wait readiness→wake 的 gate 顺序与幂等 | kernel `device.rs:3179/:3261` 在 Live/Armed route 下验证 `(claim-1,0)`；相同 pending/sequence 重试只产生 empty preview。commit 先 Device pending，再 WaitCore exact batch。`interrupt_claim_wait_and_ack_share_one_recoverable_sequence` 等实际通过。generic Wait Terminal 缺口仍归已有 wait 提案，不在本轮重复立项。 |
| D14 | ACK 必须 exact pending sequence，物理 complete 后才清本地 level | Native ACK 是 canonical zero deadline owner closure；kernel `:3348/:3404` 验 exact Armed/pending/Wait snapshot。HS `:3784` 校验 Delivered tuple、读取可信 ISR、complete，再 finish；owner 保留 completion journal，直至本地不可失败 ACK 收尾才允许新 claim。两个 IRQ/ACK host fixtures 通过，HS backend tests 未执行；不能从 scripted status 推出真实 PLIC 正确性。 |
| D15 | revoke 先 Terminal/封闭新工作，未知结果保留原 operation | gateway `:1190` 在 operation mint 与 interrupt shutdown 前做完整 local preflight，Revoking/Closing 保留 route/pending 与 exit owner；operation exhausted 负例验证不先 Terminal。quiesce/revoke/reply-loss fixtures 通过；Prepared map 必须由原 composite 收尾，revoke 不得悄悄删掉它的 pin-use。 |
| D16 | D90 回收需要可信 stop + 全部 detach，Close 不等于 physical release | HS `:3836/:3903` exact Revoking quiesce/reset；DMA/MMIO 计数归零才发 terminal Released，重试不重复 hardware stop。kernel lifecycle finish 先验证 Source destroy 与 released grant，才提交本地 Revoked，最后 ref/receipt gate 控制 recycle。早期 Close、revoke、quiesce 和 final receipt fixtures 通过；本轮没有新四根故障或整代 D90 guest 运行。 |
| D17 | active external 可以使用已选定的事件就绪抢占 | IRQ §2.24.7.1 当前写“也不强制抢占”“只有 idle 才允许…选择”，与 `formal_runtime.rs:4879` 对 MmArmed/MmActive/Pm/Ordinary 的事件尾预检/提交矛盾。同因追加原 scheduler 文档同步项。保留不推进 sepc、不写 syscall reply、不变 Waiting，terminal-only/empty batch 不抢占；前轮28项 scheduler checks 未重跑、不计本轮，当前 handler 仅静态核对。 |
| D18 | D124/Device 的现代 transport 纯机制与 authority 分开 | `virtio-mmio-core` 承担 Version2、features、queue spans、activation/reset/interrupt closure，`virtio-block-core` 复用它并持 block geometry/completion。3+8项 helper tests 通过。数值 queue address/feature 成功不是 DMA/lease authority；没有采用冻结 legacy Version1 作为当前运行证据，也没有对外部标准做新增认证结论。 |
| D19 | block completion 与 reset outcome 由原 request/epoch owner 消费 | `virtio-block-core:341` 校验 exact used id、checked expected length/status，Read 与 Write/Flush 的有效长度分开；Device 文档保留单 credit、exact Buffer custody、reset-only outcome 和完整 LBA 边界。此次8项 core helper 只证明传入 facts 的形状；provider Endpoint 数据面、Flush durability 与真实容量继续沿原单独任务和既有 C4 证据。 |
| D20 | 当前 evidence 与带日期 checkpoint 不互相覆盖 | Device §6.3 的旧六根/十根段明确以“截至2026-08-28”开始；§8 的 host/不可达记录亦带日期。它们保留历史，不能因旧数字就补入 current-roster 修正项。IRQ 的条件式“只能由 harness 给出”继续是证据门，不据此推导 C3/C4 尚未通过。 |
| D21 | 当前切片不提前完整 DEV-2/普通用户设备形态 | Boot-bound block/RNG 单 profile 与 single-vHart 是当前有界输入；Network/UART 的 BindDma 路由稳定拒绝 UnsupportedOperation。IOMMU 泛化、全部 enabled resource 矩阵与普通 workspace driver 生命周期仍按既有后续门处理；不增加没有 consumer 的 manager，也不借这次 audit 开 C5 apply。 |
| D22 | 声明、实际 host 执行、cross 与观察分开记数 | 初始126项声明中73项既有 tests 实际通过，53项 HiveBase 声明未执行。另1项改名并追加断言的原 Native fixture 为错误现状观察，不能与主线原名合并当成两次覆盖新增机制。cross check 通过不等于执行 HiveBase tests；全部原始失败、修复和 parser correction 保留。 |

## 实际验证与限制

主线命令都使用 `--locked --offline --lib FILTER -- --nocapture --test-threads=1`，独占 root-owned cache：

| run | package/filter | 结果与分类 |
|---|---|---|
| 01 | sos-kernel / device::tests:: | 21通过，host authority/state fixtures。 |
| 02 | sos-kernel / device_gateway::tests:: | 31通过，host gateway/composite fixtures。 |
| 03 | hivebase / device::tests:: | RC101，依赖 sbi-rt 在 arm64 host 不识别 a7/a6/a0/a1；编译阶段，没有 test result。 |
| 04–06 | HiveBase bootstrap_interrupt/device_quiesce/device_gstage 声明 | 因03的同 target 编译限制未发起命令；11+3+5项仅声明，加03的34项共53项未执行。 |
| 07 | shared / device_gateway::tests:: | 10通过，纯 codec/typed grant checks。 |
| 08–09 | virtio-mmio-core、virtio-block-core / tests:: | 3+8通过，authority-free helpers。 |
| 10-cross | hivebase formal-boot,c4-memory-import / RV64 cargo check | 首次 PATH Homebrew cargo/rustc 无该 sysroot，E0463 missing core，RC101。 |
| 11-cross-stable | 同上，明确指定 rustup stable cargo/RUSTC | RC0，生产 cross 编译；不执行测试，不是正式 ELF/栈/签名门。 |
| observation-01 | worktree 单项 exact observation | RC101，仅新 test 输出缺 std::println! 宏路径；没有选择测试。 |
| observation-02 | 同一 exact observation，仅修输出宏路径 | RC0，1 passed/0 failed/0 ignored，输出 key55/key54 获准不同 attachment。 |

观察 worktree 为已有 `mm-runtime-review`（HEAD `277731d4afc15872a4e798809cbfee8bfc568925`），新增改动仅在 `#[cfg(test)]` 中改名并追加本地 admission 观察。三个前存 test seams 保留；Device gateway 生产段与主线相同。第二 pin 来自 host 受信 fixture，在相同 driver/profile 下造出 valid live pin；**未穿过当前 C4 MM profile 的单次发布门，未第二次调用 HS，也没有普通应用/真实硬件可达性证明**。key55 和 key54 两次本地预留分别撤回，原 Live attachment 仍存在。

初次观察编译错误仅改 `println!` 为原模块已有的 `std::println!`，初版 metadata/patch 保全。观察输出发生在 libtest 的 test status 行中间，runner 初版按单行尾 `ok` 解析导致派生通过计数错误；raw 未变，已按 `running 1 test`、唯一名称与最终 `1 passed` 更正，并保存初版 metadata 和更正原因。这不是测试失败或额外重跑。

## 证据与后续归属

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/device-irq-dma-20261003/README.md)保存126项物理声明、39个 baseline Git 输入及 observed SHA、源片段、完整原始 argv/env/UTC/RC/stdout/stderr、隔离 patch 和 prior seam 边界、两个 proposal 的输入/范围变化、strict validation 与只读核对脚本。Atlas 的 HiveBase 物理位置存在过期项，本报告以当前物理行号为准；scoped 空结果不作全仓缺失证明。

两个本轮 owned Cargo targets 清理前合计1,577,204KiB，按确切路径删除；已有 worktree 和 prior seams 保留。所有新修正 tasks 均未勾选，权威正文未改；并行 M1/C5 设计保留并排除本轮提交。未读取私钥或改启动工件，不把本轮 host/cross 结果代替 C3/C4 原出口、长期 DEV-1 VERIFIED 或登录/shell/普通应用闭包。

## 后续修复追踪（2026-10-04）

上文 key55/key54 获准不同 attachment 是修复前的隔离观察。独立 [dma-binding-key-generation-integrity](../../dma-binding-key-generation-integrity/proposal.md) 已在 Device generation 原记录中加入 DMA key 高水位，按原 composite 撤回冲突 pin-use；[执行证据](../../dma-binding-key-generation-integrity/evidence.md)记录 1005 项 host 回归、RV64 formal 构建及未运行的 guest/硬件边界。MM pinned 请求身份与 block ordering 仍由各自 change 持有。
