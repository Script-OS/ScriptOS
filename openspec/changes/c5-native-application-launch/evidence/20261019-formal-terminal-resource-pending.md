# Formal terminal resource pending：有限修复

基底 `c7a1b5ab994643759aa936c5ac98cc575cf09686`，归原 F2 / root teardown / 2.5.5 / 父7 的已确认P2，不新增任务ID。

## 1. 原因与改动

原 typed Release 在已应用但回复 Uncertain 时保留原 operation，并合法返回 WouldBlock。上一片 custody-v9 的实际 Host 叶子走到此处，失败于测试驱动 unwrap；它没有执行 riscv terminal CSR 入口。c7 驱动已显式重试并通过。因此本片不能把该旧FAIL记作 terminal 入口的匹配 red→green。

原 `formal_progress_generation_exit_rust` 最后一条资源调用把所有 Err 转入 `formal_runtime_stop`，无法继续这种合法 pending。本片只增一个 private 无状态 Result 分类函数：Err(WouldBlock)→Ok(true)，其余 Result 原样保留；该原 terminal caller 在原 stop 之前调用它。true 继续原 kernel-only activation；原 assembly 每轮重置 idle SP，false 才 WFI。IRQ-off、current/SATP 检查、无用户恢复以及其他错误 fail-stop 保持。

共用 `progress_generation_resources` body/顺序、Active/resumable idle、早期 PM/ordinary/root D90 和 `formal_trap.S` 逐字保持。没有新 owner、phase、registry、cursor、ABI、wire、权限、Root/profile 或预算。

源码只有 `formal_runtime.rs` 和原 `formal_runtime_pm_current_tests.rs` 两项，714源其余712项逐字同基底。测试仅在既有 finite Host 物理尾的真实 WouldBlock 分支把实际 status 送入同一个生产 classifier，断言继续；Ok(false)保持 idle、WrongState 保持 Err 的两个决策负控同时保留。原224793B测试前缀、方法名/属性、同Page exact retry、10ACK、真实Completion/parent Vacant(nextgen)及lateClose不再退款断言均保持。不新增测试方法或替代 Runtime。

这是实际叶子→生产分类逻辑的 Host 组合，加原 terminal caller 的源码/实际 linked 绑定；Host 不执行 riscv CSR 入口。叶子仍合法返回 WouldBlock，不改为 ACK 或已完成。完整 `progress_generation_resources` 联合执行、真实 terminal CSR/Guest、Root Device/HS/整代物理闭环仍开放。

## 2. 原执行门

三个 Kernel 完整未过滤 profiles 共4405P/14原I、0F/0filtered、3实际测试exe。逐项对照c7的完整 Counter，所有原状态、ignored reason、shouldpanic、执行次数精等；不增加或删除方法。忽略项不算执行覆盖。原11-profile中的 Services/SDK/Packaging 不依赖这两源码，本片没有机械重跑。

| Profile | Passed | 原ignored | 实际exe |
| --- | ---: | ---: | ---: |
| kernel-default | 1196 | 4 | 1 |
| kernel-formal | 1587 | 5 | 1 |
| source-caller | 1622 | 5 | 1 |

原 Cargo build-finished/Running、实际测试exe及.d均保存。default/formal 的 .d 含 formal_runtime、不含 current_tests；SourceCaller 的 .d 同时含两项。fresh SourceCaller 消费本片 fresh producer 的22公开输入与2个 opaque stat-only，实际运行同一个原7-world方法及其首次 Uncertain→classifier→exact retry/10ACK 断言。不另用过滤测试凑门。

Fresh producer 完整20calls、Native13原15executions全部通过。两Kernel各原54runtime+1bootstrap+1restore，原7项call-depth fixture每侧各一次，共14项：long-v0/mapped/bounded/boundary-exact四正向status0，cycles/unknown/boundary-reject三拒绝status1，两侧合计8正向+6拒绝；16个公开ELF逐节成本保留。两侧runtime最大248400≤507904，bootstrap SYSTEM64192/NORMAL64032≤65536，restore0，原预算不变；static linked proof只约束布局/调用深度，不签runtime/HS峰值。strict SYSTEM9实际21events、九canonical Ready request/reply同frame/PC+4、restore与finish，GDB/QEMU均0且非timeout；只签Ready回归，不代签P2 Guest或完整M1。

- system terminal linked root：`{"root":"formal_progress_generation_exit_rust","bytes":248400}`。
- normal terminal linked root：`{"root":"formal_progress_generation_exit_rust","bytes":248400}`。

相对c7公开ELF成本：

| ELF | 文件字节变化 | .text变化 | .rodata变化 | .data | NOBITS |
| --- | ---: | ---: | ---: | --- | --- |
| assembled/boot-formal-m1.elf | +0 | +12 | +16 | 逐字同 | 尺寸同 |
| inputs/normal/assembler.elf | +0 | +0 | +0 | 逐字同 | 尺寸同 |
| inputs/normal/audit.elf | +0 | +0 | +0 | 均无该section | 尺寸同 |
| inputs/normal/mm.elf | +0 | +0 | +0 | 逐字同 | 尺寸同 |
| inputs/normal/pm.elf | +0 | +0 | +0 | 均无该section | 尺寸同 |
| inputs/normal-kernel.elf | +32 | +26 | +0 | 逐字同 | 尺寸同 |
| inputs/system/assembler.elf | +0 | +0 | +0 | 逐字同 | 尺寸同 |
| inputs/system/audit.elf | +0 | +0 | +0 | 均无该section | 尺寸同 |
| inputs/system/block.elf | +0 | +0 | +0 | 均无该section | 尺寸同 |
| inputs/system/entropy.elf | +0 | +0 | +0 | 均无该section | 尺寸同 |
| inputs/system/mm.elf | +0 | +0 | +0 | 逐字同 | 尺寸同 |
| inputs/system/package.elf | +0 | +0 | +0 | 逐字同 | 尺寸同 |
| inputs/system/pm.elf | +0 | +0 | +0 | 均无该section | 尺寸同 |
| inputs/system/raw-store.elf | +0 | +0 | +0 | 逐字同 | 尺寸同 |
| inputs/system/rng.elf | +0 | +0 | +0 | 均无该section | 尺寸同 |
| inputs/system-kernel.elf | +32 | +26 | +0 | 逐字同 | 尺寸同 |

## 3. 唯一证据索引与清理

全部request/receipt、原始stdout/stderr、实际saved exe/.d、source快照与whole patch在本地 `target/evidence/m1-20261019/formal-terminal-resource-pending-v1/`。产品在 `/Users/lordcasser/workspace/scriptos-artifacts/m1-terminal-pending-c7a1b5ab-20261019-v1`，strict SYSTEM9在 `/Users/lordcasser/workspace/scriptos-artifacts/m1-terminal-pending-c7a1b5ab-system9-20261019-v1`。

- candidate `candidate-v1/freeze.json`：119486B / `9d000fea42c3688804f6cacb0f62fde9836e323c1d8373e1b6f6e42a0618eedc`。
- whole patch `candidate-v1/whole.patch`：3845B / `25f07ac10dab4e24879c55ecd127ce0d0f2ddf86e5fd4026d34eda139a962f9b`。
- execution manifest `final-execution-manifest-v1.json`：256527B / `f6630931a36d19ced1ac18e8e5e9a67c094bf2f97e0e46a25570970799ae57e8`。
- full roster `full-roster-audit-v1.json`：1572B / `be6f8f5a193bb5e0a81ad068bfa698da296fc9846f94b2f311da6fed19a383e6`。
- fresh full SourceCaller receipt `source-caller-full-v1/receipt.json`：190442B / `6f050fcafd195b4e772405b3af92e4e8ca2f157cc632eda5476ae4b4bb257930`。
- 最终fullSC实际saved exe：72526880B / `0ce873c4cb71b0ad816633ec4631e6474f79f392c51d9f6fa30e4411faa3a28a`；.d：13360B / `83bb2b2fa67a68716f0e380e039e14431942dab32c25b11228becb81bac00d49`；Compiler fresh=false。

185公开 Native inputs 在清理前由 root/reviewer 实际hash；全部作业结束、独立核实且lsof空后，只清本片自有Cargo Native/Host target与home。68个已核Native cache输入转历史；117公开输入、3个opaque stat-only、产品/Source/证据及3个saved测试exe/.d保留。具体删除字节与保留重核见本地清理收据；全局registry/git symlink目标不动。agent没有读取/解析/哈希外部Source/raw/private handoff/私钥、Guest参数或私有layout；原producer/编译Rust/原verifier内部消费opaque材料。

## 4. 后继

仅该terminal结果分类接点有限修复。原c7已确认P2记录保留为历史；不得把Host分类断言升级成完整terminal CSR/Guest或整代资源执行。

下一片回到原initial-capability owned staging合同：fresh Move→Receive→AcquireTarget后由真实PM首stage，复用原source/coordinator、pin/escrow及LA/parent账，先冻结production source-table、stage/commit/Close/death整组前置，不松现有zero-staging guard，不造Namespace/provider grant。

Required全槽/Namespace、159 provider/owner-client/bulk/Device、实际PM binary+硬件/外部HS/Guest、完整Unhealthy物理尾与持久journal/typedClose/行回收、父7/8、DYNAMIC、F2/M1继续开放。原142checkbox字节/顺序/state保持。源码与执行期间21项规范/合同/ledger的before全部保持；最终四ledger与handoff仅依新精确CAS更新，其余16项规范/合同逐字不改。
