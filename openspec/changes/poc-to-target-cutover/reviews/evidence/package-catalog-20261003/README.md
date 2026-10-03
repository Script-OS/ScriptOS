# Package/catalog 审计证据

输入为 `df308280d5d9e5c08e8d55580a9713a83f95dcde`。`runs/` 的57个文件和库存是原 ignored target 证据的逐字节副本；三个原文与五个片段按同一 Git baseline 保留，113个输入以 Git blob SHA/长度引用。`test-summary.json` 从原 stdout 重建142个唯一通过和1个忽略，源码声明由只读验证器独立核对。

原 runner final 的 formal ELF 说明包含“not provided”，但本轮没有采集该环境变量状态，不能将这句 metadata 当作 unset 观测。实际 stdout 明确 formal ELF case ignored，并附 requires SCRIPTOS_FORMAL_PACKAGE_ELF 原因；没有执行该 case。派生摘要保留此限制，不修改原日志或重跑 Cargo。

交付检查初版以固定词面核“四处文档范围”时误报失败；初版和更正保留在 `delivery/`。实际四个限定入口与4项未勾 tasks 已核对。所有 raw EOF 空行按精确白名单保留，不为文本检查改写原字节。

验证器构建期间已按本轮实际 schema 修正：`commands.json` 持有 argv/时间/RC/hash，actual test names/声明在各 `NN.meta.json`，不使用不存在的 commands.actual_tests 字段。此修正在首次执行前完成，不是 Cargo 或已失败 verifier 的重跑。manifest 由根代理在全部交付材料完成后冻结；验证器只读取原日志/Git输入，不执行 Rust 或授予运行权。
