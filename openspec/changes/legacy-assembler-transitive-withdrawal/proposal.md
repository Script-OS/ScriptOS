# 保留装配器撤出受影响的传递依赖者

## Why

旧F1 `remove_entry`只查绑定目标等于被移除条目的直接依赖者。合法A→B→C提供关系中，移除A会停用B并注销B的provider键，但C仍active、绑定仍used且继续提供C键，目标B已经不可查。原reconcile还会按相同revision跳过B/C，增量活跃键集合与同图从零装配不同，见[逐项报告](../poc-to-target-cutover/reviews/20261004-legacy-assembler-reconciliation.md)。

这是限定旧VERIFY/F1核心的P2；原审计未执行固定F1、NORMAL或formal消费者，不能据此宣称普通应用实际启动失败。本 change 已完成保留核心的传递撤出修复；宿主与RV64证据见[evidence](evidence.md)。

## What Changes

由原有限条目表计算受影响依赖闭包，依赖者停止提供并撤绑定后再回收provider；传递consumer不能继续active并指向已撤出的provider。保留无关条目和不自动重试规则。

## Capabilities

`skip_specs: true`，补齐原D40受影响子图撤出不变量，不增服务、图owner或协议。

## Impact

限定`service_assembler.rs::remove_entry`及原reconcile接点，复用MAX_ENTRIES=4的已有表与原注销接口。旧效应替换、IPC借用、realm、正式D90/AssemblyRevision与C5启动分别处理。本次不扩建旧POC。
