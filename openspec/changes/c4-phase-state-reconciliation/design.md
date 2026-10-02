## Context

项目要求唯一 ActiveBatch，tasks 勾选必须同时回填 plan 和 phase。当前提交只更新验收尾部而保留旧当前状态。能力语义仍由 docs/architecture 与 docs/interfaces 持有，实施账本不反向改写架构。

## Goals / Non-Goals

**Goals:** 每个当前入口指向相同事实、证据与下一窗口；历史记录可追溯；不误开 C5。

**Non-Goals:** 不删除历史证据、不实现 C5、不归档 umbrella、不因全绿 host 测试自动授予 VERIFIED。

## Decisions

以验收复核后的结论原子更新当前投影；若 C4 门仍未闭合，列出具体剩余门；若闭合，仅声明 C4 phase exit 并固定 C5 执行窗口前置条件。将新增审查 change 标为 proposed backlog，不形成第二条 apply 主线。接口只修改实现事实段，保持 normative wire/ABI 不变。

## Risks / Trade-offs

仓库有大量带日期的历史状态；不能按全局字符串替换改写历史。检查所有当前入口与链接，但只修改确实过期的现在时陈述。
