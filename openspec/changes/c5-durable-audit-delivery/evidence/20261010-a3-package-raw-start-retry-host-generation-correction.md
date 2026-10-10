# A3 d11 Host 代际标签更正

2026-10-10；范围：task 2.3d.11a。原发布 commit `d421ccc86ac684cee2d0f72a27782fd3e3ce528a` 的四个归档成员被误标为 `producer33-source-and-test-facts`。Host 编号与 Native producer 编号是独立序列，Host33 不能据同号视作当前 producer33 的 host 证据。

## 精确更正

原 [manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261010-a3-package-raw-start-retry-manifest.json) 中以下四个 `category` 对当前证据无效，均应解释为 `historical-host33-a3-d5-only`：

- `completed-tests-v33.json`
- `source-inputs-before-tests-v33.json`
- `source-inputs-after-tests-v33.json`
- `toolchain-v33.json`

它们真实属于 A3 2.3d.5：633 份源文件、services/shared/kernel/packaging 四套历史 host 运行。原字节、摘要与归档中的事实均保留；它们不参与当前 producer33 的 Host60/635 源绑定。各成员原 bytes/SHA/mode 及更正分类见 [JSON](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261010-a3-package-raw-start-retry-host-generation-correction.json)。

## 当前绑定

原归档内 `completed-tests-v60.json`、`host-final-summary-v60.json`、两份 `source-inputs-*-tests-v60.json`、`toolchain-v60.json`、`host60/run/receipt.json` 与 `producer-v33/completed.json` 是当前对应证据。Host60 完整受影响 services suite 为 355 passed、0 failed、0 ignored；Host60 前后源映射与 producer33 的 635 源映射相等，当前仓库全部 635 源的完整字节亦匹配。历史 Host33 与当前源共有部分变化 122 项，当前新增 2 项。

Root 本轮流式读取 855 个 tar header 并核 exactset；对上述 11 个成员重新核完整 bytes/SHA/mode，核 gzip CRC/EOF 与零尾。没有重新验证其余成员的 payload，也没有重跑 Cargo、Native 或 guest 门。actual RC0 / chunk `b64a7f`；未封存 reader 的一次 API 调用错误及前序 schema 检查路径错误另有保留，均未改变产品或原归档。

原 manifest SHA `bbe50210fc15b70d51060bd6d48cbc8e3bb6c4feeb88dca4049cd2c29f161021`；原单片 archive SHA `6599eab56658f2a2a5ddaa35edf9cdf633b91bf333e9b73e630d6bdea17f03b5`。本轮前后完整读取确认两者不变。本补充明确保留并纠正原误标，不替换原收据。

原 [d11 有限验收范围](20261010-a3-package-raw-start-retry.md)不扩大：strict 首次九 Ready 不能证明动态 WouldBlock 恢复、同盘重启、Native 容量/Buffer 恢复或完整 F1/M1。ABI 文档另项处理。
