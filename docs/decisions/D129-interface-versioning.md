# 接口与持久格式版本治理（D129）

> 状态：2026-08-29 用户确认。权威规则见
> [`interfaces/versioning.md`](../interfaces/versioning.md)；本文件只记录决策与理由。

| # | 决策 | 理由 |
|---|---|---|
| D129 | 所有正式规范文件、human-readable contract release 与 runtime contract identifier 统一使用 `vMAJOR.MINOR`。major 只用于破坏性、不向后兼容变化；minor 只用于新增且必须保持同 major 已有合法输入/调用的语义。现有 `xxx-vN` 基线直接迁移为 `xxx-vN.1`，不建立 `vN.0`、旧文件或兼容 alias | 单数字同时被当作“第几版文档”和“线格式 revision”会掩盖兼容边界；两段版本能在命名层表达用户确认的 breaking/additive 规则，而 Git 已承担历史保存 |
| D129-A | 现有 wire 中的整数 `version/revision=N`、magic/domain 中的 `vN`/`0N` 继续表示 major family，文档 minor 迁移不改 bytes。没有规范化 optional extension/negotiation 的格式不能做 wire-affecting minor 变化，必须推进到下一 major 的 `.1`。major 变化默认不保留 dual parser 或 fallback | 把 `1.1` 强塞进已有整数或 reserved bytes 本身会制造破坏性格式变化；把 major family 与发布名分层，才能让本次命名整理不改磁盘/ABI，同时阻止未来借“minor”偷改 mandatory wire |
