# 保留装配器在效应前拒绝歧义 provider 键

## Why

保留图的格式检查没有识别跨 entry 的同名 provider 键。IPC-REG 对同键覆盖，但只记录共同的 assembler PID；`provider_name_of` 则返回首个匹配条目。两个条目都记录 reg=true，实际注册只有一条。移除其中一个会注销仍存活条目的键；另一个条目装配失败时，L-Raise 也会注销原已存活 provider 的键，留下 active/reg=true 与 lookup NotFound 的矛盾。

原修复证据假设图内键唯一，但所查合同没有把它定义为已经执行的 legacy 准入规则。当前源码宿主观察确认上述撤销归属缺口，见[逐项复审](../poc-to-target-cutover/reviews/20261004-assembler-replacement-consumers.md)。本项为独立 P2，现已在旧图准入处修复；[实施证据](evidence.md)限定其宿主与RV64验证范围，不扩大为不同调用者授权或正式 typed bindings 的缺陷。

## What Changes

沿原有限图准入，在任何注册、旧图撤出或新效应发生前识别并拒绝无法确定条目归属的重复 provider 键。失败保持既有活跃图和注册事实，不靠先覆盖后回滚重建另一个 owner。实施时固定拒绝结果及原同一 entry 的 revision 替换边界。

## Capabilities

`skip_specs: true`。这是旧表示无法实现 D40 可逆效应的输入准入修正，不新增跨条目覆盖、多 provider 选择、registry/owner/ABI。D71 已选择 typed consumer-local bindings；不对正式多版本图施加旧平面键唯一限制。

## Impact

限定保留 assembler 图/包检查及现有注册效应接点。独立消费者失效、旧注册撤销、传递移除和 IPC 借用各沿原项目。若 C7 删除旧图入口，可用删除及替代 consumer 证据关闭；未实施前不得把测试假设描述成准入保证。
