# B1 2.5.4：Active MM pager gate 实现 checkpoint

日期：2026-10-10。对应原 `c5-normal-workspace-runtime` 2.5.4；本次保存实现、原 owner 联合控制与实际双 kernel 静态门。**2.5.4 仍开放**，真实 Native FaultTerminal/CapInvoke/uaccess/trap-return 与完整两侧运行继续按原项验收。

## 源码边界

原 FaultTerminal 完成 ordinary D90 后，尾门已经调用 `validate_formal_terminal_source`。pager 产生效果前也已有完整的 `authorize_ready_boot_pager_binding`。本次处理后续 dispatch/current-execution 回复使用的 Active fallback：原 `validate_formal_current_active_root_trap` 只消费 generic started-root provenance，再按 MM index 选择 `MmActive`，没有在该门消费 MM Ready、Committed handoff、Active control 与 PM D90 barrier。

在原 `is_mm` 分支复用既有 `validate_formal_terminal_source(target, &execution, true)`，生产逻辑增加三行。该 helper 借用同一 lifecycle、ledger、boot 和 MemoryControl，校验当前执行、完整 MM StartFact、Ready、handoff/control phase，并通过 `preflight_user_execution_admission` 消费原 PM barrier；没有递归回 Active gate。PM 的 generic 分类拒绝、早期 Armed/committed-MM 的完整两根形状、普通根身份和 Unhealthy terminal-only 路由沿原 owner。

为了在 Host 调用实际门，原 started/active 两个 validator 的 cfg 扩为 `any(test, target_arch = "riscv64")`。控制直接扩展 `ready_mm_terminal_source_uses_original_handoff_control_after_seed_d90`：同一 `FormalRuntimeStorage`、Life、FormalPublication、VM、ledger、Fault 与 handoff/control，保留原 finite policy 和 scripted resident gateway；不新增 publication/身份 owner。

## 实际红与回归

- Host69：先只加控制和 Host cfg，生产 MM 分支尚未修复。原 seed `foundation=0b011` 的 D90/FaultTerminal 完成后，实际 Active gate 对 canonical MM 返回 `Ok(true)`。只把该 runtime 的 MemoryControl 换为 Vacant，保留当前 process/thread/frame/SATP/kernel-stack、MM StartFact、ledger 与 Committed handoff，旧 gate 仍 `Ok(true)`，与期望 `Err(WrongState)` 冲突。实际 Cargo **101**、Root runner **1**，session `89184` / chunk `f1181c`；原失败二进制、完整输出和 637 输入已保留。
- Host70：复用完整 helper 后，同一控制拒绝 Vacant，恢复原 control 后通过。独立 seed 仍 Active，Unhealthy validator 拒绝；Foundation `0b111` 的 Active gate 拒绝，原 Unhealthy validator 返回同一完整当前元组，原 pager 新操作拒绝和 PM D90 `ProcessExiting` barrier 控制继续通过。
- 实际完整 M1 suite **1256 passed / 0 failed / 4 ignored**；default **1098 / 0 / 4**。session `41233` / chunk `423831`，Root runner RC0。原 FaultTerminal、生命周期/VM/调度、typed reply、stale/replay 与资源控制一起回归。

该 Host 控制通过实际 current/hart/VM validator，仍不执行 RV64 硬件入口、CapInvoke/uaccess 或真实 guest 回复。单因素反事实验证 route gate 的合同，不能代签生产状态下的 pager bypass。

## 原生产 RV64 工件与资源门

Producer41 执行原 `crates/boot/build-m1-machine.py`，采用原生产 Audit，Host70 与 producer 的 **637 个输入逐项相同**。实际 **20 calls / 17 artifacts**，原 SYSTEM9/NORMAL4 **13 Native** Stack/SP 证明通过；session `8880` / chunk `eee498`，RC0，耗时 `188.54573558300035s`。本次没有执行 QEMU/GDB。

对两个实际 kernel 分别运行原门：SYSTEM session `90952` / chunk `0519b1`、NORMAL session `59149` / chunk `f2efee`，均 RC0。每侧 kernel **51** 根、bootstrap **64272B / 65536B**、restore prefix **0B**；同图仅 SIZE16 的反事实按原门 RC1 拒绝。原 HS `_start` **123552B / 131072B**。三 terminal copy/frame、continuation/assembly boundary、Native SP/random padding、排序/递归与原资源上限均沿原 verifier，不提高预算或删除门。

保全实际 host dependencies、Cargo/dep-info/include receipts、target metadata 与所有静态输出后，Root 删除本次独占 `audit-pager-active-gate-native-20261010-v41`：回收 **1600261392B / 2713 文件**，target absent，受保护输入全量前后稳定。实际 session `4060` / chunk `5c69e7` RC0；复用 Host target 继续保留以供后续任务。

## 归档与可回读绑定

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261010-b1-active-mm-pager-gate-manifest.json) 绑定 **239 新成员 / 2250 logical payloads / 1990 prior references**；完整 gzip **64698040B**，两 part 均不超过 40MiB。Root 归档 reader 实际 session `19123` / chunk `9fbcf9` RC0，逐成员核大小、SHA-256、mode、完整成员集合、gzip CRC/EOF 和 tar 零尾，并完整复验四份前置归档。Source69 的红、Source70 的修复、三实际 Host 二进制、原 producer、双 kernel 门、实际依赖/cleanup 与候选读源记录均保留。原失败输入和已执行 runner 不重写。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| manifest | 1782193 | `8d1f532a536234c7644051f5789213ebfee9637bdeec36a85a1c9ab4bba07541` |
| [part-001](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261010-b1-active-mm-pager-gate.tar.gz.part-001) | 41943040 | `d9569793fee51ce9eaf2e50705add3af7503b52f9b497e6c78f649480fdc325d` |
| [part-002](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261010-b1-active-mm-pager-gate.tar.gz.part-002) | 22755000 | `aaa6a87e0cbbbbbe1d82a1d6be8661834bcba7a9750c720ca9c02b71bd6ae44b` |

验收范围：实现与有限联合 owner 控制、实际 RV64/static checkpoint。真实双側 seed/Foundation 故障、native 下一次 MM trap 与回复、完整 seed failure consumer 和 M1 继续开放。
