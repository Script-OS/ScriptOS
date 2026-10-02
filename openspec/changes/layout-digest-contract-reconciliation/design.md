## Context

MappingSetDigest 提交 canonical MappingRecord；InitialLayoutSeal v5 再封装其 opaque digest，与后者自身字段版本分开。D125 已明确 class 紧随 share mode 编码，并以 v6 域完成无兼容切换。当前代码及 boot import 体系没有 v7 路径。

## Goals / Non-Goals

使当前 ABI10 所继承的字段表能计算与现有权威一致的 v6 initial MappingSetDigest。此项只修规范冲突，不改变编码字段、security class、population、授权或 runtime projection，不承诺普通装配已运行。

## Decisions

1. 对照 D125、boot bundle、启动架构及函数逐字段确认 initial record 的 canonical 编码；以原 v5→v6 决策消除两个 ABI 表里的 v7 文字，不能为迁就副本而把实现升为 v7。
2. 保留 MappingSet 与 InitialLayoutSeal 的分层和现有独立 domain；不把 Kernel ABI10、Startup ABI2 或 SOSMMI5 的版本数字套入 MappingSet。
3. v8.1/v9.1 是当前继承条款的基础文档，修正共同契约副本并检查 ABI10 引用能到达修正；不引入运行期旧 major 协商。带日期且真实描述历史格式的材料保留。

## Risks / Trade-offs

现有 `layout_digest_commits_charge_population_and_both_guards` 证明字段变化进入当前内核 digest，未独立重编码 v7 表，也不是公共 producer 的真实互操作验收。修文时逐字段核对即可；若另发现编码差异，单独立项，不在文档同步里混入 Rust 变更或偷偷重生 golden。
