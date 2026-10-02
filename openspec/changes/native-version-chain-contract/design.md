## Context

Native 原始 ELF 只在包内容验证阶段解析，运行权来自后续 exact assembly、MM seal 与 StartCommit。纠正版本记录地址含义不授予执行权；当前 C5 仍是设计门。

## Goals / Non-Goals

准确描述已采用的标准链语义与现有拒绝边界。当前不修改 Rust、fixture、容量常量或 profile ID，不新增 fallback、不限定为某一版 lld 排布。

## Decisions

拟将“不能越过下个 record 边界”替换为：header 的 next 只定位下一 header，不界定其 auxiliary chain；每个记录的完整字节范围必须在唯一 file-backed PT_LOAD 内；VERNEED 和 VERDEF 的全部 header/aux 范围统一拒绝 overlap/alias。链计数和最后一个 next=0 仍精确匹配；非终止 offset 仍前向、至少跨过自身记录并按 4 bytes 对齐。

不在此修复中重新定义“header/aux 访问”容量用语或增加新上限；若容量语义另有冲突，应独立审计，不能凭实现反向扩大 normative 限额。

## Risks / Trade-offs

下一 header 地址不是 aux 的上界，不等于允许重叠。验收必须同时保留 grouped/interleaved 正例和覆盖 header/aux 字节重叠、共享 aux、错误计数/终止的负例。本轮 `cargo test --locked -p packaging --test native_dynamic` RC=0，8 passed；这是 host parser 证据，不是普通 Native 启动证据。
