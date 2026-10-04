# 验证证据（2026-10-04）

- D125 §“目标切片”将 `MemorySecurityClass:u8` 放在 `share_mode` 后，并明确将 `LayoutMappingSet v5` 推进到 v6；boot-bundle-v1.1 §class propagation 与 startup-and-exit §MappingSetDigest 均声明 `ScriptOS LayoutMappingSet v6\0`。
- `crates/sos-kernel/src/lifecycle.rs::layout_mapping_digest` 对每条 record 先写 kind/share，再写 class byte，并使用 `ScriptOS LayoutMappingSet v6\0`。ABI10 §开篇将未列条款继承自 v9.1；v8.1 §4.3 又链接至 v9.1，形成明确继承链。
- v8.1/v9.1 §4.3 的 domain 与唯一格式陈述已统一为 v6；InitialLayoutSeal 仍只封装 opaque digest，未改实现或历史证据。
- 所涉 Markdown 相对链接均存在；`openspec validate layout-digest-contract-reconciliation --strict --no-interactive` 有效，`git diff --check` 通过。
