# 旧 lore DiskBackend 完整验证后再接纳半区

## Why

逐项审计 L13–L16 确认 P2：attach 仅检查 magic，接受 version=2 和未claim半区；mount/attach 将超界 used 截成 part_bytes；扫描结束不要求恰好耗尽 used；mount 还在扫描前落claim，已知坏日志失败后消耗第一半区。

真实 unchanged rlib + 4-sector host fixture：上述 version/claim 均 attach Ok；39-byte完整记录声明 used=40也 Ok；512-byte完整记录声明 used=513也 Ok；另一坏日志 mount 返回 truncated 后 claim0=1，重试改选 part1。合法 attach 对照零写、完整读回。见[逐项审计](../poc-to-target-cutover/reviews/20261003-lore-store.md)。

## What Changes

在旧格式仍保留时，统一准入版本、claim形状、几何/used范围及完整日志结束条件；拒绝截断/尾部残余，禁止用 clamp 掩盖损坏。mount 的确定性准入检查全部成功后才落claim。此项已在保留的 host `DiskBackend` 路径实施；该路径仍非生产后端。

## Capabilities

`skip_specs: true`。修复 retained host backend 的现有重挂载/半区选择语义；不引入 RawStore v1 格式或新 block 接口。

## Impact

限定 backend.rs 与 disk host 回归。该后端已撤出生产链，不新增 Flush、journal、receipt、并发 claim协议或 durable store承诺；不恢复 DiskBackend→typed block 接线，不作为兼容fallback。若 FINAL-1 先删除旧实现，使用 exact removal/替代证据关闭。
