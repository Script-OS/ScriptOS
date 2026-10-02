# Native immediate user memory / copyout 只读证据索引

本索引固定于 HEAD `e2e0d79ae1c648a205af5b9a8c1f8fd950ff65dd`，按指定 ABI 与 IPC 架构条款定位到源码函数、汇编 label 和测试声明。此处的行号索引证明对应声明/源码片段可被定位；测试声明本身不证明该测试已执行，`include_str!` 源码顺序断言也不等于运行了真实的内核状态机或硬件 uaccess。下表会区分源码文本断言与 fixture 状态机测试。架构/ABI 文档是规范依据，不能由实现源码反向替代。本文不判定缺陷，不宣称完整 Native ABI 已可用或全仓不存在其他入口。

## HEAD 与输入文件 SHA-256

| 对象 | SHA-256 |
|---|---|
| HEAD commit | `e2e0d79ae1c648a205af5b9a8c1f8fd950ff65dd` |
| `docs/interfaces/kernel-abi/native-abi-v10.0.md` | `2e7503e2649a07f8ac6caf3b29f4c2a5ef3ff89e04783b6cdcc9eee9329e03ae` |
| `docs/interfaces/kernel-abi/native-abi-v9.1.md` | `a1ff18d8565324dd963b9056e552c928c6c74cce3a8da869716337e052467b82` |
| `docs/architecture/kernel/ipc.md` | `abb1678b234a00084252f6ae346f1259bfd51f9bb7725c321eda7be052509f99` |
| `crates/sos-kernel/src/uaccess.rs` | `28c5c84026ab1590368912ba5dec442ceee5e69ccb0b1be5c566e85b564ac7c8` |
| `crates/sos-kernel/src/uaccess.S` | `527a4049f3981817c7733f96316955942fb2fd068fc7462715a4d0a88ae825d7` |
| `crates/sos-kernel/src/formal_trap.S` | `7e93c531180263f3b5a6f9af782935525530c086964fef66ee919ea6baba1197` |
| `crates/sos-kernel/src/lifecycle.rs` | `6ed0760758eb861d07e60d391e2477b568b91b7ed231aaf893a330d82aacdc92` |
| `crates/sos-kernel/src/formal_runtime.rs` | `87e0f85c54d8baaea5242ee486de31ad733c36200da4980e148d684f72d37a65` |
| `crates/sos-kernel/src/production_runtime.rs` | `c9d71ef72e8f04db9d10f4fc78f7658de84541728b7914dfefd7c8464c321226` |
| `crates/sos-kernel/src/ipc_core.rs` | `a4d2057f7aa7c751961220362c607c6cdab37ea0b17298fe9b8592f15d4c3b94` |
| `crates/sos-kernel/src/vm.rs` | `0ad6b8260b34819448ef2a3dd7be2d2b053bf001d86c37b1255f425b43a231f0` |

## 主题映射（12 项）

| 架构 / ABI 主题 | 实现声明、函数或汇编 label（文件:行） | 测试声明定位及其类型 |
|---|---|---|
| v10.0 规范继承关系与范围 | v10.0 明确继承未重述线级条款：`native-abi-v10.0.md:7-11`；v9.1 Native immediate uaccess：`:427-442`，Receive：`:659-685`，TakeResult：`:752-785` | 此行为文档范围定位，无运行时证明 |
| Current identity / SATP / root 绑定 | `lifecycle.rs:1105-1117` permit 固定 process/thread/epoch/AddressSpace/SATP；`:16230-16240` 当前执行接口不接受身份参数；`:16310-16356` 从 current publication 找 Live Process/Thread、owner、root/ASID 并重算 SATP；`vm.rs:805-809` SATP 编码 | `lifecycle.rs:37122` `current_user_range_binds_exact_live_mapping_and_two_resident_pages` 是生命周期 authority fixture；`:37240` projection/permission/residency drift fixture；`:37328` malformed range 与 current lookup fixture |
| Range checked arithmetic / canonical 半区 | `lifecycle.rs:16288-16308` checked add、last-byte、canonical 与 same-half 检查；`vm.rs:95-108` canonical 与半区定义 | `lifecycle.rs:37328` fixture 覆盖 overflow、zero、超长、noncanonical 及 lookup 顺序 |
| Mapping、resident leaf 与最多两页 | `lifecycle.rs:16358-16417` 限两页，对每页唯一 Live MappingRecord、generation、权限、resident 查询并存入 `CurrentUserPageFact`；permit page facts `:1073-1095` | `lifecycle.rs:37122` 实际 authority fixture 跨两个 resident pages 并检查 mapping/resident facts；`:37240` 检查 projection、权限和 residency drift |
| Security class 与 secret mappings | `lifecycle.rs:16242-16257` control snapshot 限 Ordinary；`:16260-16271` boot fault key 要求 SystemSecret；`:16274-16285` Audit record write typed gate；`:16381-16391` 按 required class 和 private RW/NX 检查；普通 `prepare_current_user_range` 传 `None` 可供 typed IPC uaccess | `lifecycle.rs:36890` fixture 对比 Ordinary-only control snapshot 与普通 IPC uaccess 的 secret 支持；`:36824` private SystemSecret current pages fixture；`:37164` Audit 写 permit 两页容量 fixture |
| Read / write immediate copy adapter | `uaccess.rs:39-67` `copy_from_current_user`；`:74-82` 完整 `copy_to_current_user`；`:88-126` 同 permit 分段 copyout 与 subrange checked arithmetic；外部 leaf `:128-135` | `formal_runtime.rs:12577` 是 `include_str!` 对汇编/包装器源码的断言，不执行硬件访存 |
| Uaccess 汇编 leaf 与 exact user instruction labels | `uaccess.S:21` `__scriptos_uaccess_copy`；`:41-44` `__scriptos_uaccess_load_byte`；`:59-62` `__scriptos_uaccess_store_byte`；`:76-84` `__scriptos_uaccess_fault_resume`；`:108-147` `_uaccess_fault_trap` 检查与恢复 | `formal_runtime.rs:12577` 使用 `include_str!("uaccess.S")` 查 label/指令存在及文本属性；属于源码字符串检查 |
| Marker / SPP / cause / PC / fault 与 outer CSR 恢复 | `uaccess.S:39-45,57-63` marker 仅围住用户 load/store；`:112-147` SPP、cause、exact load/store PC 及 fatal path；`:91-99` 恢复 `sepc/scause/stval/sp`；`formal_trap.S:42-81` trap entry 与 uaccess 分支 | `formal_runtime.rs:11867` `formal_trap_source_spills_only_supervisor_stack_before_identity_gates` 与 `:12577` `formal_uaccess_checker_is_artifact_neutral_and_closes_spi` 都读 `include_str!` 并比较字符串顺序/存在性，非硬件 trap 执行 |
| Endpoint Receive precommit / commit / final revision | `formal_runtime.rs:7596` `formal_provider_receive_path`；`:7705-7729` 取得及验证 write permit；`:7750-7770` body precommit；`:7772-7811` current table/revalidate；`:7817-7824` commit；`:7840-7850` final revision；precommit envelope helper `:5361-5370` | `formal_runtime.rs:15137` `formal_active_provider_receive_route_preflights_future_wakes_and_copyout_before_commit` 是 `include_str!` 顺序断言；`:16122` scratch shape fixture。`ipc_core.rs:9365` 是 host IPC state fixture，检查 sink failure / revision publish 顺序，不运行 Native user copyout |
| Invocation TakeResult one-shot 与 final revision | `production_runtime.rs:8713` preflight、`:8761` abort、`:8774` revalidate、`:8870` commit；trap leaf `formal_runtime.rs:8785`；precommit helper `:5349-5358`；commit 后 revision `:8906-8919`；核心 split API `ipc_core.rs:5004-5138` | `formal_runtime.rs:14993` 源码文本顺序断言；`ipc_core.rs:8059,8153,8250,8422,8550` 是 host IPC prepare/abort/commit/replay fixtures，不运行 user copyout；`production_runtime.rs:18336` 是实际 IPC authority fixture（Start/Receive/Reply/Wait/Take/Close），不代表硬件 uaccess 执行 |
| AuditDrain typed gate 与 656-byte copyout | `lifecycle.rs:16274-16285` Audit 专用 Write permit；`production_runtime.rs:10888-10949` typed authority、permit 与 identity 核验、编码/revalidate、整块 copy 后 commit；trap router `formal_runtime.rs:8459-8474` | `lifecycle.rs:37164` 是 permit 两页 fixture，不执行 copy；未在本次列出的输入文件中定位到专门执行 AuditDrain trap + Native copyout 的真实状态机 fixture 声明 |
| FaultReceive 192-byte envelope copyout | ABI 条款 `native-abi-v9.1.md:1645-1664`；`formal_runtime.rs:6782-6860` typed request、fault delivery prepare、permit 与 execution identity 核对、写 body/revision 后 commit；router `:7031-7032` | `formal_runtime.rs:11715` 是 Fault `stval` page-base helper fixture，不是 FaultReceive copyout 状态机测试；本次输入文件中未定位到直接覆盖完整 FaultReceive + Native copyout 的测试声明 |

## 测试索引类型与边界

`formal_runtime.rs:11867,12577,14993,15137` 的测试函数通过 `include_str!` 读取源码，断言 token/label 存在或字符串顺序；它们是源码结构检查，不是汇编执行、trap 注入或 user-memory copy 证明。`lifecycle.rs:36890,37122,37240,37328` 通过 fake authority / VM fixtures 调用真实 Rust permit preparation 状态机，检查 current projection、range、mapping、permissions、resident facts；它们不执行 RISC-V 汇编。`ipc_core.rs` 的 TakeResult / Receive 测试和 `production_runtime.rs:18336` 操作的是 host IPC authority fixture；它们覆盖 IPC 状态转换，不执行 Native user copyout。上表明确标记了本次未发现专门状态机 fixture 的 AuditDrain 与 FaultReceive copyout 对应项；这只是指定文件和主题下的定位结果，不是全仓 absence 结论。

## 范围说明

仅按指定 HEAD 记录确定性只读证据索引；未运行 Cargo、构建或测试，未改 main 源码、OpenSpec、docs 或 Git 状态。新增目标文件为本索引本身。没有作缺陷判断，也没有据此声称整个 ABI 已开放或可用。
