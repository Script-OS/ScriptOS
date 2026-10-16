# Ordinary retained creator：取消后的容量与重放边界

本记录属于原 `2.1y.3a` 联合实施前置，不新增 owner 或 change。2026-10-13 独立
review 已实际确认固定槽的回收条件；这是当前内部 owner 的功能限制和未闭合的
consumer 合同，不宣称尚未交付的 ordinary wire 已发生用户可见回归。

## 实际观察

使用完整隔离 candidate-v4，复用原 `lifecycle_ordinary_creator_tests` fixture，
仅添加一项 review-only 测试，未修改产品实现：

1. 同一 live child LA 下，launch 501–516 分别 Validate、取消为 NoCreator、ACK。
   重复 ACK 成功，所有 Query 返回原无 AS 终态，AS free pool 不变。
2. 第17个不同 launch 517 的 Validate 返回 `ResourceExhausted`。此前16项均已终态
   且 ACK，`ordinary_creator_retirement_ready()` 为真；旧501精确重放仍返回原 key。
3. Close 原 child LA 后，旧 Query 仍可重放。re-Narrow 得到不同 handle 后，新准入
   分配 key17，原16个 key 的 Query/ACK 返回 `StalePermit`，AS free pool 仍不变。

实际执行为1 passed、0 failed/ignored、1350 filtered。这个测试断言上述限制及恢复
控制，**通过不表示容量问题已修复**。首次构建因 review 测试未限定内部 enum 路径
报 E0433，尚未执行测试；原日志保留，仅修正测试路径后首次实际执行通过。

原命令、完整测试、输入清单、日志、结果与缓存清理记录：
`target/evidence/os-review-ordinary-new-20261013/c01-owner-v4/`。
冻结1945份输入前后 hash 不变，独占构建缓存已删除。
关键 owner 源 SHA-256：
`b1a88a7a40c7a60cb9b3f2b5de88e0ae125b2b8c1370f723babd567313cf5c9a`。

## 合同边界与未完成项

[启动架构](../../../../docs/architecture/execution/startup-and-exit.md)定义长期 LA。
当前 owner 允许同 LA 的不同 launch，但仅在旧 LA generation 实际退休且同 assembler
后继准入时回收最老 ACKed terminal prefix。当前 assembler 每个 instance 只保留一个
launch，取消后的完整重试 consumer 尚未接线；本测试没有经过真实 Reply/Invocation、
MM Source custody、业务结算或 Guest。

原 [design](../design.md) 的连续取消超槽数、unknown ACK、forgotten-ID barrier与
合法后继 relinquish 联合门仍须闭合。接线必须明确支持的长期 LA 重用方式，或由
真实 consumer 完成已批准的 LA 退休协议；不能只提高16槽容量或直接遗忘旧 launch
来掩盖限制。任何回收方案仍须拒绝旧 key/launch 再创建，保留未决/未ACK记录，且
不将 absent/stale 解释为已关闭或已退款。

2026-10-14 复核保留的 C02 实际测试：原 `World::new(3, ...)` 提供三个真实
BootRoot StartFacts，经原 issuer/derive 路径建立 MM、assembler A/B 和各自 child LA。
A 的 key1 完成 NoCreator、ACK、Close 后保持空闲；B 连续15次使用新 child，逐次
Cancel、ACK、Close，全部 child 均已退休。B 第16次请求（全局第17次）仍返回
`ResourceExhausted`，旧16个 key 全部可查询，AS free pool 不变。

A 的合法后继 key17 只释放 A key1；随后 B 的后继 key18 才能释放 B keys2–16，
保留 A key17。原回收循环选择全局最老 key，并在 caller/epoch 不同时停止，故
无关空闲 caller 的记录会阻挡请求方自身已退休的终态记录。每轮 Close/re-Narrow
不足以解决跨 caller 的进展限制。修复须保留其他 caller、unknown 和未 ACK 记录，
并分别覆盖同 caller 重放与跨 caller 回收；本测试不覆盖 A 死亡或真实多 assembler wire。

C02 首次实际执行 RC0，1 passed、0 failed/ignored、1351 filtered；1944份非测试
输入保持原 hash，只有隔离测试文件追加。命令、测试、日志、输入核对和结果保存在
`target/evidence/os-review-ordinary-new-20261013/c02-owner-v4/`；独占构建缓存
378091973B 已清理。此次复核全部六项工件 hash 与收据一致，未重复执行既有测试。

本项保持开放，沿 `2.1y.3a` 实施和验收；不改变现行 ABI、LA权威合同或槽数。

## Current one-shot consumer applicability refinement

`target/evidence/os-review-capacity-scope-20261014/result.json` 只读冻结19份
源/配置/合同且首尾无漂移，未重跑历史测试、未新增harness。当前assembler bin
Ready后仅一次selected_target→Narrow→bind→begin_launch→deliver_and_cancel→
close_local_custody，随后永久sleep；成功输入也先Cancel Building。只有已知
Settled/NoCreator才关闭仍在local的Source与child LA，ordinary_closed清binding
和launch；未知或尚无terminal时fatal，不假装关闭或开始新launch。

因此同live LA连续17次的C01内部反例没有对应当前生产序列。每VM仅一个assembler，
SYSTEM9与NORMAL4分别运行独立kernel/MM/object表，不能组合成C02共享retained表。
同MM存活下多assembler或替换incarnation若正式支持，才需验foreign/dead oldest
阻挡；当前one-shot bin未交付该重启/热接管消费者。历史机械限制及收据不撤销，
本轮未证明新可达容量回归，也不据此要求扩槽或新增per-caller回收结构。

既有consumer有限Host测试使用原owner/consumer但kernel observations/Close为
callback；当前11模式测试源码每次也创建单operation，本轮未执行或补签它们。
最小当前门是真实Native/Guest已知terminal后的Source/LA关闭及unknown不复用；
首次交付连续重试时，按实际Close/re-Narrow或明确支持的同LA重用策略联合验超槽、
旧ID、pending/unknown ACK；多caller门按真实支持范围启用。父3a仍开放。
