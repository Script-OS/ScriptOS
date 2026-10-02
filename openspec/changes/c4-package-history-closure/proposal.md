## Why

逐项核对 tasks 5.3 时确认 P2 恢复语义缺口：Native Package Entry 先由 `package_raw::recover_with` 恢复完整 journal 和 revision Refs，再由 `verify_winner_records_with` 只检查 machine catalog 的节点。历史 Published/Existing revision 若不在当前 catalog 中，其根记录和对象闭包没有进入完整检查，后续 catalog 验证仍可成功。

原 `package-publication-design.md:103–121` 要求下一代 mount 后核对 journal、已发布索引及闭包；journal 成功但闭包缺失或不符必须恢复失败。`package-publication-journal-v1.0.md:118` 也要求历史成功绑定已验证索引、根记录和全部闭包。metadata 核心明确把 contents 留给 adapter，本问题发生在 adapter 与 Entry 的组合，不是该核心单独成功的错误。

临时复现构造 catalog 外 A 的合法 Prepare→Published 与 exact revision Ref，A 的 canonical record 指向未提供的 index/fragment；catalog 内 B 有真实完整 Native fixture。实际 recover → bind catalog → verify winners 三步都成功，A 的历史 publication 仍可查询，严格 transport 脚本证明没有读 A root/children。该复现证明组合路径遗漏，不宣称已在签名盘或 QEMU 观察到故障。见 [审查与复现](review.md)。

## What Changes

- 在 Package pre-Ready 恢复流程核对完整 journal 中成功 publication 的原 candidate binding、actual winner record 和原对象/证明闭包，不限定当前 catalog 选中集合。
- 复用既有 raw reader、record/mapping 与公共 verifier；恢复不完整时撤销观察并走原 ReadyFailed/D90。
- 分开历史持久完整性与当前信任准入：原 key 撤销不能回滚完整历史；catalog 仍按独立本代 selector 检查 current trust。
- 新增组合回归及原 raw 持久 corpus，覆盖 catalog 外成功历史、不同 candidate 的 Existing、缺 claim/record/index/fragment、错长度/revision 和失败重载。

本 change 只立项，不修改实现。Prepare/NotPublished 仍不是成功 publication，不要求尚未发布的 pending candidate 已有完整子对象。空 journal 加离线已发布 catalog 继续允许。

## Capabilities

既有恢复要求的实施修复，`skip_specs: true`；无新架构需求、capability、持久格式或 ADR。权威仍为原 Package publication design 和 journal/record 接口。

## Impact

主要范围为 `crates/system-services/src/{package_raw,package_recovery,package_runtime}.rs`、Package Native Entry 及相应测试。可能影响 Entry I/O、heap/call-depth 和 Audit 调用预算，实施时随真实工件重新核对，不能直接继承旧证据。最终正常/故障验收由 [c4-runtime-acceptance-evidence](../c4-runtime-acceptance-evidence/proposal.md) 复验，状态同步后置。
