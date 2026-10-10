# F4 / P2：catalog 外历史成功 publication 的闭包未检查

基线：`939306ef`，2026-10-02。关联 task 5.3。

## 规范与实际组合

- `openspec/changes/poc-to-target-cutover/package-publication-design.md:103,118` 要求下代恢复核 journal、已发布索引及其闭包；journal 成功但闭包缺失/不符必须恢复失败。
- `docs/interfaces/storage-formats/package-publication-journal-v1.0.md:118` 要求 Published/Existing 绑定已验证索引、根记录和全部闭包；其后对 owned metadata 核心的分工明确把 contents 留给 adapter。
- `crates/system-services/src/package_raw.rs:76` 的 `recover_with` 只 DescribeSession、读 Head、journal bytes 与 revision Refs。
- `crates/system-services/src/package_recovery.rs:143` 核 historical positive index；其余注释明确不做 candidate contents。
- `crates/system-services/src/package_raw.rs:458,471,513` 的完整 winner verifier 仅遍历 `verified.publications()`，即当前 catalog forest nodes。
- `crates/system-services/src/bin/package.rs:194,250,276` 依次 recover、bind catalog、verify catalog winners，然后提交 Ready；中间没有其它全历史闭包检查。

问题不是单独 metadata 核心返回成功，而是 Native Entry 在两层组合后未履行 adapter 的剩余义务。当前 C4 默认 offline provisioning 没有服务 Promote 历史，因此普通空历史正向用例无法暴露它；格式与 task 同时要求已有历史恢复。

## 组合复现

临时测试复用 `package_raw_tests.rs` 的现有 Fake、record/mapping fixtures 和实际 adapter 函数。只在隔离副本追加 [proof_test.rs](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c4-package-history-closure/evidence/proof_test.rs)，未更改仓库源码/测试。

1. A 用原 `record_bytes` 编码 canonical PackageRecord，取真实全文 raw ID、manifest revision、exact length；children 的 index/provenance IDs 没有提供可读 bytes。
2. 构造合法 Prepare→Published A journal、受认证 Head/anchor 和 exact A revision Ref；调用实际 `recover_with` 成功。
3. B 用真实 signed Native fixture 与完整原 index/fragment/provenance，catalog 仅含 B；调用实际 `bind_published_catalog_with` 成功。
4. 调用实际 `verify_winner_records_with` 成功；A 的历史 publication 仍可查询。
5. transport 每个 endpoint 请求与下一项脚本逐字相等。之后的所有响应只含 B 的 catalog/record/closure，任何 A root 或 child 查询都会失败。因此该测试通过也证明没有查询 A 闭包。

初次命令使用无附加 feature 的 host crate，结果 RC=0，`1 passed; 0 failed; 192 filtered out`。按实际 C4 features 复跑同一个测试，结果仍为 RC=0，`1 passed; 0 failed; 256 filtered out`；原输出保存在 [proof.log](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c4-package-history-closure/evidence/proof.log)。命令如下，临时 workspace 与专属 target 均已清理：

```sh
CARGO_TARGET_DIR=/tmp/scriptos-package-entry-proof-build \
rustup run nightly-2026-07-20 cargo test \
  --manifest-path <temporary-workspace>/Cargo.toml \
  -p scriptos-system-services --lib \
  --features c4-memory-import,package-verification \
  package_raw::tests::proof_published_unreferenced_revision_survives_entry_catalog_verification \
  -- --exact --nocapture
```

复跑时只需隔离复制当前 workspace 的相关 crates/fixtures，在副本的 `package_raw_tests.rs` 追加 proof；不应向生产测试文件写入审计证据。修复实施时再将所需反例整理为正常回归测试。

这是原始 adapter + Native verifier 的 scripted transport 组合复现，不是 physical raw disk、signed boot、service process 或 QEMU 观测，也没有声称 Ready trap 本身已运行。原 Native Entry 在这三步之后没有额外历史检查，可由上述源码直接核实。

## 修复边界

只补原恢复流程遗漏的历史成功闭包检查；保留历史完整性与 current trust 的区别，保留 pending/NotPublished、空 journal offline catalog 和失败预算语义。不要求实现 Promote、GC 或 C5。需要再用原 raw 持久 corpus 与实际 target gate 验证，不将当前 scripted proof 冒称 guest 修复验收。
