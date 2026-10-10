# 原计数阶段复现收据

冻结提交 `3fd9572435f811c7d1c58ac5418abcf6add34934` 的完整 checker、原 baseline 与正式 verifier；前两者同源证明、8 次 checker 的 argv/cwd/RC/原始输出保存在压缩包内 `original-run-manifest.json`。verifier 只读取源码，未执行。

[manifest.json](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-count-result-integrity/evidence/original-count-result/manifest.json) 列出压缩包及每个成员的 SHA256/字节数、每次执行的退出状态和输出位置；[inputs-and-results.tar.gz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-count-result-integrity/evidence/original-count-result/inputs-and-results.tar.gz) 包含原记录、输入、两份 shim 和全部输出。归档没有密钥、ELF 或 Cargo 产物。脚本里 shim 的 `exit 2` 是受控注入条件，不是声称宿主真实 wc 当时发生故障。

隔离复现时，把包内 `inputs/crates/boot` 复制为临时仓库的 `crates/boot`，另复制 `inputs/positive/crates/probe.rs` 为 `crates/probe.rs`。使用真实 `rg/awk/tr`，分别执行 `sh crates/boot/check-architecture-debt.sh` 和附带 `--expect-zero` 的调用。正常 wc 下两次均 RC1；分别把 `inputs/wc-empty-error`、`inputs/wc-zero-error` 的 shim 设为可执行并只为本次调用前置 PATH，四次均 RC0。最后换入 `inputs/empty/crates/probe.rs`、恢复真实 wc，两次正常 RC0。复现必须在临时副本，不能把 fixture 或 shim 放进生产源码。

原记录的绝对 cwd/PATH 指向当时 scratch；可移植复现应替换为自己的临时目录，不能把旧路径存在当作证据前提。原计数 8 次执行各一次；本索引没有追加执行或把 Git 读取次数计为测试。当前实际债务、formal profile、签名和 guest 状态沿各原项目，不由这一 fixture 验收。

立项后只读QA见[proposal-qa.json](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-count-result-integrity/evidence/original-count-result/proposal-qa.json)：25个成员与8条原始执行索引一致，冻结Git输入重新核哈希；本change与umbrella的OpenSpec strict均RC0，Root相关190个相对链接可解析。全局diff-check作用于共享checkout，另有Root路径限定检查；QA没有重新运行原8组测试，也没有验证peer的产品实现。
