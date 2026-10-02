## Context

项目要求唯一 ActiveBatch，tasks 勾选必须同时回填 plan 和 phase。本 change 已由用户授权 apply，属于唯一 `C4-ELEVEN-ROOT-PREPARATION` ActiveBatch 的状态修复。能力语义仍由 docs/architecture 与 docs/interfaces 持有，实施账本不反向改写架构。

## Goals / Non-Goals

**Goals:** 每个当前入口指向相同事实、证据与下一窗口；历史记录可追溯；不误开 C5。

**Non-Goals:** 不删除历史证据、不实现 C5、不归档 umbrella、不因全绿 host 测试自动授予 VERIFIED。

## Decisions

以当前验收输入原子更新投影；C4门未闭合时列出具体剩余门，不提前声明phase exit或启动C5。本 change 与其它四个C4修复子change同属一个ActiveBatch，不形成第二主线。接口实现事实段已校正，normative wire/ABI保持不变。

## Risks / Trade-offs

仓库有大量带日期的历史状态；不能按全局字符串替换改写历史。检查所有当前入口与链接，但只修改确实过期的现在时陈述。
