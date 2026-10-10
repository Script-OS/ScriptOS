# F1 2.1.2t：Assembler 的独立当前信任输入

## 完成范围

原 Assembler kind=2 StartupData 从 376-byte catalog/source prefix 硬切为 prefix 加完整 provenance-trust preimage。Package 与 Assembler 共用原 canonical encoder 和受限 policy view；最终 Manifest 对两侧实际 RootImage/StartupData 逐字核同一独立 epoch、完整严格排序 roster。StartupData revision 2、Native major 14 保持；旧 376-byte 尾区拒绝，规范见 [ABI v14 §4](../../../../docs/interfaces/kernel-abi/native-abi-v14.0.md)。不在 compiler profile 或 Ready digest 中复制第二个 trust owner。

实际 Assembler preparation consumer 将该输入传入原 Package client。client 保留原 publication/record/revision、所有 content hash、range offset/total、custody、one absolute end/same epoch 和 32768-call 总预算。完整 record/manifest 借用结束后，在原 private scratch 中收集不超过 64 KiB 的完整 provenance，再核完整 hash、非零 attestation_count×512、每个 slot 的原签名/独立 current epoch/完整 roster/exact manifest revision 和严格全 slot 字节序。任意短读仍必须完整累计；没有新增 allocator、读取预算或 Package Raw handle。

Source75 与最终 Host v3 为同一 637 份源码。实际 producer46 重建了最终 Manifest、RootImage 与两份 local kernel profile；两侧 kernel ELF 均不同于45，当前静态门实际重新执行，没有借用旧 kernel 的验收。

## 实际检查

| 执行 | 结果 |
| --- | --- |
| 四组 Shared/services/packaging/kernel Host v3 | **2684 passed / 0 failed / 30 ignored**；82 suites，79 个实际执行二进制、272309640 bytes |
| 原 Native producer46 | **RC0**；194.092 秒，原 20 calls / 17 artifacts，637 输入稳定 |
| 原 mandatory Native Stack/SP | **13 roots / 15 executions PASS**；188 固定输入、139 输出，保留原 SYSTEM9/NORMAL4 预算 |
| 两侧当前 kernel 原静态门 | 各 51 handlers、bootstrap、restore-prefix、exact failstop PASS；同图仅 SIZE16 的负向门按预期 RC1 |
| 当前 HS 原门 | **123552 / 131072 bytes**；13 green tests、56 negative mutations |
| 当前原严格 SYSTEM 首次启动 | **PASS**；原 1800 秒预算，leaf 503.114 秒、outer RC0/504.460 秒；21 events，九个同 frame/PC+4 canonical Success Ready，额外 restore/finish |

Host 拒绝项包括完整 epoch/roster 与 Manifest 不一致，即使重新批准 RootImage 并拥有有效 detached signature 也拒绝；旧尾区、伪造 key-id/domain、未知 signer、错 epoch/revision、错误第二个 slot、坏签名、重复或反序 slot。坏 proof 的测试先重建一致 record/root/hash/Observation，确保实际进入签名拒绝路径。正向覆盖完整两个 key、两个有效 slot 和 173-byte fragmented range。签名有效不建立运行授权。

## 失败历史与保留

Host v1 的两个 services 测试仍预期旧 epoch7，实际 fixture 为1；packaging 的 build_c3_common 引用了未解析的 machine 路径，编译 E0433。v1 没有 aggregate summary，原 request/log/receipt/source 保留。v2 两个 C4 untrusted-signer 测试错误地随 signer 更换独立 current roster，导致较早的 ManifestProfileMismatch；修正为原 trusted roster 后，v3 全套通过。没有放宽原签名或独立 policy 条件。

Root terminal reader v1 误将 guest inputs-after 的顶层 baseline 字段当文件路径，实际 RC1/FileNotFoundError；原件与 failure sidecar 保留。v2 只修 reader 的原 nested schema，实际 RC0，完整核对 67 producer bindings、88 captured file facts、原 strict reducer 和源码；不修改 guest 结果、validator 或预算。

最终 Host 保留118个 compiler artifacts、391项 metadata及79实际执行二进制。Native46 保留68个真实 Host proof dependencies（103529139 bytes，6个新 payload，余项按完整字节/mode复用已保留工件）、724项三类 target metadata。失败尝试的已执行二进制和原日志保留，不声称已复用 target 中所有中间编译库完整保留。Root 两个自有 target 清理 **2831985512 bytes**，protected 输入核对稳定；reviewer 和其他人的文件未清理。

review agent 分别独立核对冻结源码/Host（v140）以及 Native46/两侧 kernel/HS/retention（v141）；报告与 reader 的完整原件进入归档。其报告范围各按原 scope，不替代真实 guest 或完整 M1。

## 可复核入口与开放项

- [完整清单与实际执行信息](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-assembler-current-trust-manifest.json)：所有 payload 的完整 size/SHA/mode、固定 nominal 输入到 retained bytes 的绑定、失败历史、原执行命令/RC、源码快照和清理事实。
- 同名 `.tar.gz.part-*` 按序拼接；清单引用已完整核验的既有归档。核精确 member set、完整 payload/mode、gzip CRC/EOF 和 tar zero tail；验证分片后移除临时合并包。
- producer 初始 raw 与当前实际停止盘在外部 E 保留，归档只记录完整事实。当前同盘重启未执行。
- 源码：[StartupData](../../../../crates/shared/src/startup_abi.rs)、[最终 Manifest parity](../../../../crates/packaging/src/m1_boot_source.rs)、[真实 Package client](../../../../crates/system-services/src/assembler_catalog.rs)、[生产入口](../../../../crates/system-services/src/bin/assembler.rs)。

只关闭有限 2.1.2t。完整 graph/Namespace、参与者覆盖、source→checked Action/LoadPlan、闭包强保留、Assembly/exact target/LaunchAuthority、MM Prepared、ordinary Start、NORMAL runtime、login 与完整 2.1.2/F1/M1 均保持开放。九 Ready 只证明本次 production preparation path。
