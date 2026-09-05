# specs/ — 规格单一权威规则

本目录刻意保持为空（无 capability spec）。

**规则**：ScriptOS 的能力需求（系统必须做什么）与定量接口（wire/ABI/格式）的单一权威是：

- `docs/architecture/` —— 权威系统手册（语义、边界、不变量、状态机）；
- `docs/interfaces/` —— versioned normative specification（只有明确标记的文件才固定数值）。

因此：

1. openspec change 默认 **不创建 spec delta**（`.openspec.yaml` 设 `skip_specs: true`），除非该 change 确实改变 spec 级行为需求；
2. 若某 change 需要沉淀新需求规格，前置条件是先完成 `docs/architecture/` 对应正文 + `docs/decisions/` ADR 更新，然后把 delta spec 放入本目录对应 capability 路径，并在 change archive/sync 后与权威文档保持一致；
3. 本目录任何文件不得与 `docs/architecture`/`docs/interfaces` 冲突；冲突时以后者为准并立即修复。
