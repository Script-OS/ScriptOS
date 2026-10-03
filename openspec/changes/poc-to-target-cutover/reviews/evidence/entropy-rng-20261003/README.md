# Entropy/RNG 审计证据

输入 `bf1f7af1e2e2c5f353a8c175902f77ffdfd13730`；[报告](../../20261003-entropy-rng.md) E01–E22。确认一项生产拒绝分类偏差和一项过期当前文档，两项均 PROPOSED、尚未修改实现。

六条实际命令共40项通过：24 core（含3项既有KAT/1项deterministic机制）、5 shared codec、6 Entropy helper、1 `include_str` 静态源码断言、4 transport helper。无失败、ignored 或零选；没有签名、QEMU、真实 source/IRQ/物理 scrub 或 ordinary consumer 运行。本地KAT执行不等于fixture来源独立验证或源熵/NIST/FIPS认证。

- `runs/` 是全部原文件的字节相同副本，包含 runner、argv/env/UTC/RC、stdout/stderr、实际测试名与前后SHA；`original-copy-map.json` 固定每份身份。
- `actual-tests.json` 连接实际输出、分类、source SHA与40条物理fn声明；`inventory*.json` 是只读声明清单。初始 shared 模块限定名元数据不完整，修正版与原件均保留，未改变声明/源码。
- `baseline-inputs.json` 固定25份Git blob输入；`finding-facts.json` 保存源码/spec对照，明确不是新行为运行证明。`task-scope-snapshots.json` 另存工作中的C5任务/设计片段，不把它们视为审批。
- `external-reference.json` 只记录所读官方SP800-90A Rev.1与算法条款；没有归档第三方内容或将规范当作本OS验证证书。
- `shared-index-scope.json` 记录README/plan中本轮新增文本及HEAD-only候选；并行M1正文不纳入提交。
- `validation/` 保存三个changes的strict校验原日志。`cleanup.json` 记录专属target清理前451272KiB与删除结果；原日志保留。

验证器初版将第一条命令的 `--nocapture/--test-threads=1` 后缀错误套用到所有命令，实际只有01带该后缀。按原argv修正后重新核验，初版脚本、manifest和RC1输出保存在 `verification-initial/`；这是证据工具模板修正，不是测试失败或生产改动。

运行 `python3 openspec/changes/poc-to-target-cutover/reviews/evidence/entropy-rng-20261003/verify-evidence.py` 可只读核验manifest、报告、输入、实际命令/名称/分类、摘录、提案未实施状态与清理边界。此脚本不是测试执行器。
