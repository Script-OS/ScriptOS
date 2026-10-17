# 2026-10-17：ordinary 动态回收候选的有限接续

基底 `db7b73dc03f7389ef8ebcc6971a7b8b5dc7abeb5`。对应 handoff 第 7 项；本片不关闭完整第 7 项或 M1。

## 原事实和实现

- 原 Life `bound_process_terminations` 先验证原 bound ExitPending/Reclaiming 全表，才暴露借用迭代；BootRoot 也先校验 slot/generation/context/exit/AS，不能在形状验证前过滤。context/AS 同缺但 sticky requiresAS 仍在时拒绝。
- 原 ledger 仍决定 Root eligibility、Unhealthy 全代 D90 屏障和 canonical 顺序。Runtime 在选首候选前，完整核 actual membership 与 subject：Root 对原 canonical termination；非 Root System 对原 transferred AS lease、captured control/MM 四字段以及 Active/Revoking 整事实。User 尚无本普通 System producer，不借此扩展执行能力。
- 退出后物理证明接受真实 Frozen layout/seal/process/ServicePager、原 StartFailed producer 与同 Process join，或原 Detached reclaim witness 的 process/exit/epoch/prepare/layout digest；不依赖已关闭 Permit observation、当前 LA 或 MM Live，不保存第二 owner 表、generation 字段、游标或 global scratch。
- 原 IPC、Device 与 dynamic AS driver 复用该只读完整证明，之后仍沿原 typed IPC receipt、DriverDeviceReclaimReceipt、D130、原 Output/Private Release/ACK 和 finalizer 合同推进。
- 修复原 dynamic 尾无条件 `acknowledge_completion`：真实 closure 与 MC lease retirement 只留下 CompletionPendingAck。按 [D130-K](../../../../docs/decisions/D130-address-space-reclaim.md) 与[启动/退出合同](../../../../docs/architecture/execution/startup-and-exit.md)，普通 PM 必须先写有界 DeathJournal 再 exact ACK；kernel 不可借 BootRoot coordinator 例外提前放开 Process slot。真实 PM completion 交付/日志/typed ACK 仍开放。

## 实际新增执行覆盖

原 roster、ignored、容量和生产 profile 保持；新增 6 项测试：

1. Life 两项：BootRoot shape 必须先核后过滤；合法首记录与坏后记录，包括 context/AS 同缺但原 requiresAS 为真，在暴露首事实前拒绝。
2. World terminal owner：同一真实 child 的关闭 Permit/撤销 LA、Active/Revoking、实际 D90 Frozen 与原 D130 Detached 都能证明原 lease；实际 Life 自洽但不同 package 的 context 不能替换 captured owner。随后同一 World 的原五页 backing Release/ACK、PublishedD90 closure、MC retirement、PendingAck/allocator 背压实际执行，最后手工 fixture ACK 不代签 PM 日志。
3. World StartFailed：保持真实 A 的 DraftBound/lease/aborted Permit/原 producer 成功，只破坏另一个实际退出 B 的 context/AS 指向 A；新增 Process join 必须拒绝，之后 A 沿原 rollback/Release/ACK 完成。
4. 真实 Runtime IPC：sticky 零 Endpoint 与 pending Invocation 两场景，原 parent/PM/child/MM D90；Root→System、child→BootRoot、child 自洽不同 package 三种漂移，IPC/Device/AS 三个 driver 均先拒，合法 Root 前缀未被提前消费。实际 wake admission 拒绝不改变 pending Invocation；fresh step 产生 ProviderDead，再消费真实空/非空 provider receipt。缺 receipt 时物理 driver 等待，receipt 后实际 D130/Detached，后续候选检查仍接受原 Detached witness。
5. 真实 Runtime Device：由受控 HS lease grant 经原 `install_device_live` 设置 sticky obligation、实际 D90；缺 generation owner 时原入口拒绝且 D130 等待。受控 quiesced/released grant 只驱动原 DeviceAuthority journal，然后原生产 closure 分支实际 mint/消费 driver/exit/count typed receipt，再放行 D130；重复推进无剩余 obligation。

Device 输入是有限 Host HS grant，未执行 production transport 的硬件 Begin/Stop。Runtime 测试到 D130/Detached，World 的五页物理全链是另一 owner namespace；两者不能拼接签为同一生产 Runtime 的物理 Release/ACK/closure 完成。

## 源冻结与五门

预登记 `before.json` 的 600 个公开输入，7 个 Rust 文件变化、593 个不变；源 inventory 97348B，SHA256 `ae574cb55cc3e03d6fba60fd44a002ae73455c8ece50a7d10d2acbe2e2bbd075`。
最终 patch 49151B，SHA256 `63c75161cfa80823d49848beff44828eb3cbc35c94d535adc472d37cd68f162e`。
原文件：
- `crates/sos-kernel/src/formal_runtime.rs`
- `crates/sos-kernel/src/lifecycle_ordinary_creator.rs`
- `crates/sos-kernel/src/lifecycle_ordinary_reclaim.rs`
- `crates/sos-kernel/src/lifecycle_ordinary_reclaim_tests.rs`
- `crates/sos-kernel/src/lifecycle_ordinary_transfer_tests.rs`
- `crates/sos-kernel/src/production_runtime.rs`
- `crates/sos-kernel/src/production_runtime_ordinary_reclaim.rs`

原收据位于 `target/evidence/m1-20261017/ordinary-dynamic-reclaim-v1/`，五门归一到同一 600 最终输入，source_stable/RC0；独立 join 见 `final-source-join-v1.json`。

| 最终运行 | 实际结果 | receipt SHA256 |
| --- | --- | --- |
| `host-v5` | formal 1548 pass / 0 fail / 5 原 ignored / 0 filtered | `db16d64b6f39a0e5f541d77efc46576f3e63ae2e7b8f01cef90c41c65bcd306f` |
| `host-default-v1` | default 1170 pass / 0 fail / 4 原 ignored / 0 filtered | `8eee7d557096a1f3eaf3f397e32517cb776c8d65298cbe6f8111715457bb14dc` |
| `host-c4-v1` | 无 test C4 lib check RC0 | `0d3407aba68358dcdbd5d2b60fc75196d5aa54c8ce41db759d7fe0250a05de44` |
| `rv64-check-v1` | pinned nightly 生产 formal-m1 lib check RC0 | `b71568d15a2b16e676d356be7c900b6c0bb620354ebb7525b7c60d306038f85c` |
| `rv64-codegen-v1` | pinned nightly release lib ASM/LLVM RC0 | `a544a1db5a749706d4d6f4b48bffe5409acc4481ef490c2fcabc2b4bda87c8cc` |

Host 使用原 stable/offline/locked、32MiB 测试栈、jobs2、incremental0，无测试过滤、无容量缩减。RV64 固定 nightly-2026-07-20 和原 custom target/build-std。Host 栈不计作 Native 预算。

- `host-v5` 实际工件 69380720B，SHA256 `138c354f4fa67ba9c6f4026773d237320c1c271537e30be3c1f14705c36db079`，fresh=false。
- `host-default-v1` 实际工件 44346352B，SHA256 `89c87f2da9d16cf15c94875d4496176d3fbc24a35822774eb5231d88ba6e7ad2`，fresh=false。
- `rv64-check-v1` 实际工件 10792877B，SHA256 `74a93d53a174cac206088916f60899ba2269622247b0c39366d74b3de7086ce0`，fresh=false。

## 本轮 emitted 局部成本

实际 ASM 17361275B，SHA256 `0f02bb64cc50b8304b4dca8a733a19a9d4eaf382d50c288b78e1aef8e8022287`；
实际 LLVM 58047150B，SHA256 `992672d0b68c694692e78b8d77fa65c01be4a17b11fbe1e10934bd4b88d7f029`。
解析实际 2593 条 .stack_sizes quad/ULEB 记录；`emitted-local-report.json` SHA256 `87b749d5f9b072091401a517ff5340360dea2f73afa54f8da39e5de3105dcce5`，保留 13 个 exact emitted symbols（含原物理 driver 的一个 closure）。

| 本轮单函数 | frame B | memcpy/memset 调用数 |
| --- | ---: | ---: |
| generation_resource_terminations | 5360 | 14 / 0 |
| progress_generation_ipc_reclaim | 14512 | 14 / 0 |
| progress_generation_device_reclaim | 2896 | 5 / 0 |
| progress_ordinary_dynamic_address_space_reclaim | 2592 | 4 / 0 |
| inactive dynamic freeze | 24496 | 2 / 0 |
| formal_progress_generation_exit_rust | 32 | 0 / 0 |

原 Life producer 8912B/10 memcpy，rootless 624B、terminal tail 336B、finish 448B、dynamic handler 224B（后四无 memcpy/memset）。这些仅为该次 lib 的单函数 frame，不能求和代称完整调用图、linked stack/BSS 或 SYSTEM/NORMAL 53 门。实际类型保持原 Dynamic18704、MM/enum20336、scratch25584/align16、FormalRuntimeStorage30896128/align4096，无新 global owner/scratch；不继承旧成本验收。

## 失败历史与未关闭项

- host-v1：5 个编译错误（Endpoint import、iterator PUB lifetime bound、GrantBounds/GrantCeiling 调用）；修复后继续原整套。
- host-v2：完整 1545 pass / 1 fail / 5 ignored / 0 filtered，新 Invocation fixture 只捕获 caller、漏 provider identity，StalePermit；补 exact 两方身份与真实 Endpoint retain。
- host-v3：Device operation authority import 编译错误；改用原 boot-generation authority。
- host-v4：完整 1546 pass / 2 fail / 5 ignored / 0 filtered，新 fixture deadline 超 policy 与未关闭 creator Permit，原 gate 正常拒绝；按原合同修 fixture，没有放宽 producer。
- host-v5：全部修正后 1548 pass；最终源仅以 source-final-v1 与五门认定，失败程序/日志/request 保留。

继续开放：同一生产 Runtime 的原 Output/Private backing Release/ACK→PublishedD90 closure→MC retirement→PendingAck、真实 Device gateway Begin/Quiesce/Release、PM completion read/DeathJournal/typed exact ACK；User/typed Ready、完整 Root/PM/MM trap、完整 Native20 13 根 producer、实际 SYSTEM/NORMAL 53 门、硬件/Guest、登录/shell、/app、/deps、F1/F2/M1。冻结/typed receipt/D130 不等于这些出口完成。

未读取或 hash 私钥、opaque Source、原始 disk 或 private handoff；有限 HS producer 只消费原 path/typed input。本片源码和审查账本按原职责分离，审查结论由既有四账本记录。

## 磁盘清理

执行工件和依赖/指纹已保留；两次 lsof 确认无打开文件后，仅删除本轮 `target/m1-f2-host`、`target/m1-f2-kernel`。原缓存 allocated 共 708001792B；这是移除缓存的毛分配量，不是保留证据副本后的净磁盘增量。实际回执 `cache-cleanup-v1/receipt.json`，未清理其他项目缓存。
