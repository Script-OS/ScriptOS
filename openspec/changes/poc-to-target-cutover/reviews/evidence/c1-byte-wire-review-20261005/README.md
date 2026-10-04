# C1 Byte wire 独立复审证据

报告：[有限独立复审](../../20261005-c1-byte-wire-review.md)。本证据绑定父 f3a、两份候选 overlay，以及实际发布 `3fd7ccc452fb141cae7ae8609b7a00e7555d05a1`，不签署完整 C1 或 guest。

[inputs-and-results.tar.gz](inputs-and-results.tar.gz) 保存86项实际 shared 输入和 fixtures、baseline stdout、两源码 overlay、11项已发布源码/文档、42项测试的命令与原始输出、probe两轮输出与包装错误、独立 Git QA 和 strict 日志。共325个成员、11155358逻辑字节；SHA256 `a70fa898191413ca5fe0401ffeb47b49c4bbed95612aa16a38012364446db05d`。没有编译产物。成员逐项大小与哈希见[manifest.json](manifest.json)。

- `manifest.json` 与 `source-inventory.json` 区分221项列举、42项执行，以及86项 baseline/overlay 输入；后者从保留的实际 Git stdout 重建，所有最终输入复查匹配。
- `filtered-1.stdout`、`filtered-2.stdout`：2+40项现有测试通过，RC0。直接 rustc 编译原 shared library，default features，不运行 Cargo。
- `probe/probe-execution.json`：两个输出集共12条观察、6个唯一案例；meta分层的直接 decoder 输出。包装器两次缺字段 KeyError，精确子进程RC未落盘，字段保留null，不能算成已签收的RC0测试；另最初盘点parser错误发生在编译前。原始错误均保留，没有补造或复写结果。
- `published-candidate.json`、`git-qa/commands.json`：11路径、完整 commit/parent、live origin/main、86/86输入与已提交Git字节一致；Git QA仅查证既有测试，不重跑。
- 两个 `strict-*.stdout/stderr`：C1与umbrella的strict检查RC0。它们只校验OpenSpec格式。

运行 `python3 verify.py` 可无解包、无执行源码地核对全部成员、86输入、42项实际输出、probe的缺失RC、11发布路径及报告SHA。重跑源码时需在解包后使用与保留命令等价的相对路径；本 verifier 不进行编译、运行或联网。
