# B1 approved source 完整 root provenance 固定复验

固定实现 `4631ceaac3a64656062ea0ec7a69dc4e22b91c2a`，父提交 `c864491b97adbc0d919a22b95816ca424ba7135e`。本片补齐原 B1 2.2 的 host source 输入信任门；独立复验 **18 passed / 0 failed / 0 ignored**，未发现该限定修复需要再次修改的实质问题。真实九/四根生产链、provisioning、父 source lease、两側 handoff 与 guest 仍开放，不因此勾选 B1 或完整 M1。

## 原 task/spec 与固定实现

| 原合同 | 固定实现与独立检查 | 结论 |
|---|---|---|
| B1 同一完整 machine manifest 决定拓扑、两 kernel、root approval 与 build trust，不由输入证明另选 policy。 | `encode_approved_m1_boot_source` 255 行先从同一 Manifest 取得 policy/topology，重建两份实际 kernel artifact，再完整核对两侧 bundle。随后逐根调用同一 `manifest.provenance_policy().verify(attestation, root.package_revision_digest)`，最后才编码 source。 | 正确保持实际内容批准 → detached provenance → source 编码的顺序；未增 root/source owner 或第二套验签。 |
| SYSTEM/normal 的 canonical 九/四根全部消费可信 provenance，错根、缺根或多根不能遗漏检查。 | 两套 attestations 为必需参数，数量与已批准 root roster 全等；逐项 expected PackageRevision 来自重新核对过的 bundle/profile。错误保留 VM 与本地 root index，并传递原 `BuildProvenanceError`。 | 没有 optional fallback、只验一侧或证明自报 expected revision 的路径。 |
| detached attestation 固定 PackageRevision、policy epoch 与可信 signer；不把内容证明当执行权。 | 既有 shared verifier 精确解析 512-byte canonical 记录，校验 expected epoch/revision、trusted roster 和 strict Ed25519。原 manifest 检查继续拒绝 boot 与 provenance 相同 key ID 或 public key；本片未改这些 owner。 | host 校核成立。签名通过不产生 ActionHandle、启动 grant 或运行身份。 |
| 相同包可用于不同 VM，workspace/context 则各由本地批准门核对。 | 正例将相同 PackageRevision 的同一有效 attestation 用于两 VM；实际 workspace、角色、generation、身份、charge owner、对象与 handle 记录仍在原 bundle 门核对。 | 允许复用是现有 provenance 合同的结果。PackageRevision/attestation 不承诺 VM，不能另加 workspace 签名含义。 |
| source v2、slot/control v2、Manifest v6/tag2 与 topology v3 保持单一 canonical preimage。 | detached proofs 不进入 source bytes。固定父子比较确认三段原 helper 和六份 shared owner 文件完全相同；序号 7/8 在同一 policy 下仍改变 source digest。 | 无 wire/identity 新分支。低层 canonical encoder、signed-slot 字节预备器仍是无权威 host helper。 |
| 完整 B1 必须有真实生产入口及两侧 boot consumer。 | 在固定 Git 的 `crates/` 与顶层 `machines/` 共 418 份 Rust 中核对 24 条限定名称候选；approved encoder 为 1 声明、10 test 调用，没有发现该范围内的产品调用。 | 本片只补 host 输入门。该限定搜索不是全项目调用图，也不证明尚未交付的生产入口存在。 |

三个未改 helper span 为 `prepare_m1_signed_slot`、`encode_m1_boot_source` 及包含其对象检查 helper 的 `validate_approved_local_bundle` 区域；六份未改 shared 文件为 machine generation、build provenance、M1 source/slot/control 与 boot policy。逐 byte/hash 比较和固定行读回见归档 `root-static-fixed-readback.json`，静态顺序不作为 guest 执行证明。

## 独立执行与语料边界

从固定 Git 提取 **644** 份声明输入：前次 Root 的 643 路径并入本片 peer 的全部 159 路径，新增一份 M1 source 规范。每份保留 Git blob/mode/bytes/SHA；两个已删除 helper 的 tombstone 保持不存在。peer 的 159 份仓库源码/build metadata 与固定 Git 全等；这些输入不全部等同 compiler 实际读取的 source 文件。初次 WIP 捕获的 11 路径中，9 份非任务投影与固定提交全等，2 份 task/plan 在发布前更新，未声称全部 11 份相同。

在独占冻结目录使用 stable aarch64-apple-darwin 1.98.1、匹配 RUSTC/RUSTDOC、`--locked --offline`、incremental=0、jobs=2、64 MiB test stack，执行一次：

```text
cargo test -p packaging --lib --locked --offline 'm1_boot_source::tests::' -- --nocapture
```

退出 0，实际执行 **18** 项测试；全部声明输入的 bytes/mode 前后相同。新 provenance 用例是 **一个 Rust test**：13 根各 6 类负例产生 78 次拒绝断言；两侧 empty/short/long 和 reverse 再产生 8 次，合计 **86 次测试内负向断言**，不能计成 86 项测试。未知 signer 与错误 epoch/revision 的样本仍各自有效签署，另覆盖 signature tamper、长度 511、reserved 非零及完整正例。root、kernel ELF 与 build records 为原 host 合成 fixtures，验签真实执行；公共 test seed 来自既有源码。

peer 的[完整 packaging lib 收据](../../c5-normal-workspace-runtime/evidence/20261006-b1-source-provenance.md)为 154 passed / 0 failed / 10 ignored，不能当作 Root 本次的独立全套执行。其 [627380-byte 归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-source-provenance.tar.xz) SHA-256 为 `8ae2f78abb16135207635ffe027ab08caabca8128c32df9f9c791ff67c20921c`；独立读回 221 个成员、220 个 payload 与 159 份固定 Git 输入，全部相符。其中两份 `.elf` 是既有 Git native-content 测试输入，不是新增交付 ELF；10 项 ignored actual-ELF tests 没有算作通过。

peer 的 363 条外部编译输入 hash 在 Root 执行后与本地公共 Cargo registry 逐项相符；没有归档外部 bytes，也没有 Root 执行前的独立比较，不宣称完整 compiler-read、toolchain/environment 或 hermetic 闭包。完整 argv/env/toolchain/RC、原 stdout/stderr、初次盘点和最终 QA 都保留在[校验清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-provenance-fixed-20261006-manifest.json)及[Root 归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-provenance-fixed-20261006.tar.gz)。归档先读回再清理本次独占临时 Cargo 残留；未清理其它 agent 或共享缓存。

盘点修正也保留原记录：最初把历史 evidence 中 47 份 `.rs` 算入 active scope，后来限定为 418 份；误查的 helper 名称不代表实际 signed-slot helper 缺失；初次 peer QA 把既有 `.elf` fixture 误认为新交付工件，固定 Git/input manifest 核对后修正。它们是审计范围/oracle 修正，未记为产品缺陷。Atlas 的旧全局结构索引只用于定位，判断和计数均回读固定 Git 内容。

## 未完成项与后续顺序

本片不包含新 RV64 工件构建、正式门、raw 发布或 QEMU，也未访问受保护启动私钥。此前正式门的 PID 808/800 与裸地址 626/610 失败证据没有由此改变。

继续沿原 B1 2.2/2.3/2.5 完成实际九/四根 artifact orchestration、统一 provisioning 与两实际 kernel/local adapter、九 raw caller grants、approved source/pair、HiveBase 父 source lease、两側 local handoff、分类/seed failure 和资源/guest。F1 的已批准 immutable Assembly/exact target 与 SYSTEM scoped grant、F2 普通 MM Prepared、BP2/BP3 持久选择和真实 loader 仍开放；后续再完成可信登录、shell 与普通应用的 `/app`、`/deps` 消费。host codec、内容摘要和当前测试通过不能代签这些交付。本报告不改产品实现、不新增 OpenSpec change，也不把现有开放项标记完成。
