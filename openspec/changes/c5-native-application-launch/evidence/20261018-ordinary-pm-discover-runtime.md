# 2026-10-18：真实 PM-current 的逐槽 Discover 授权联合

## 本片边界

接 `522f7993b894ccb2d877c0a7e15b31a660ce3dde` 已提交的 Core，实施 `ORDINARY-PM-DISCOVER-RUNTIME-01`。修改前713源与最小三文件登记在 `before.json`；tasks单路径仅登记[ ]的CAS另保存在 `task-registration-v1.json`，不覆盖原before。产品只把原 completion_ref 借用入口改为pub(crate)、加入原ordinary-start Runtime方法、扩展原SYSTEM9 sourcecaller测试。Native21保持，无新opcode/SDK/server、owner表、phase plan或持久cursor。

原current PM gate从唯一publication/ledger/MM/VM重新取得完整Process/Thread/frame/stack/SATP，要求Active且health无failure；方法比对这五元组，再用原sealed coordinator合同。没有Unhealthy fallback，已有缓存也不能绕过健康/权限拒绝。线上的descriptor/deadline/transport协议还未交付，本内部入口不能代签它们。

单原物理槽先借用Core投影，actual Root membership与subject双向核；真Root还须原ledger exact Term相等才skip。普通System核完整WorkspaceGeneration；Term沿retained MM/MC原AS-owned lease做物理身份联结，kernel-minted unACK Completion已过Core原tombstone/closure校验，可在原AS和ordinary MC lease/payload退役后识别，不能重新要求已不存在的live owner。所有共享字段借用结束后，只复制必要504B Term进入短mut Core，完整重投影后再cache/issue；不复制1144B Completion、不借整Runtime或重建owner。

标准库嵌套Result保留两层语义：outer错误为current/health/授权/invariant拒绝，不授权cursor前进；outer成功保留原checked next，inner Ok(None)为合法空槽/Root skip，Ok(Some(raw,epoch))为原canonical Coord，只有inner HandleTableFull为known-noeffect且保next。未知transport仍由后继consumer保原cursor/call精确重试，本片没有实现该wire状态机。

## 同一Runtime执行边界

沿原SYSTEM9 ready/Presented/Bind/Freeze、attempt9和stable raw FormalRuntimeStorage，解析实际Assembler slot5 issuer，原五页creator/Prepared、canonical typed Move/Receive与owned core Commit/Fault views。实际child current沿原terminal scratch、Life/Fault/Wait/VM/publication提交退出并选择健康PM，不先杀Root，不改ledger/health。只用Host callback观察硬件SATP，core Commit不冒称PM StartCommit trap或server。

completion场景先不Acquire目标；PM经原Wait park到inactive，原dynamic driver执行D130，原五页backing Release/ACK闭包及published finalizer关闭原AS、退休ordinary MC lease，再经真实readiness/future wake恢复同一PM current。全局MM的MC仍保持原Active，这与ordinary operation payload退役不同。PM首次Discover该unACK completion，不依赖旧Permit或已消失的lease；随后夹具crate-private exact ACK仅验证eligibility排除/旧raw保留，不冒称PM DeathJournal/typed ACK交付。

对抗覆盖wrong current/role及完整execution、完整workspace generation-only、System assembly-only物理lease漂移、Root membership两方向、满表known-noeffect保next、满表exact cache replay，并在cache存在后重复三种context漂移。Root[4] Life-only D90故意造成Life/ledger tear用于反向Root授权负控，与合法Root复合D90区分；历史RNG不是foundation的问题见下。

## 历史保留

v1只是未运行初稿。v2候选compile0、1PASS/1FAIL/1581filtered：第二case已执行真实D130/五页backings/finalizer并确认MC owner None，但把原AS历史观察误预期为Err。原address_space_phase对g→g+1明确返回Reclaimed；只修测试断言。v3修正AS断言并补cache后context负控和OOB，过滤诊断2PASS/1581filtered，不能当完整验收；review随后发现末尾仅MAX.is_err不能隔离Unhealthy绕过。

v4增加valid child cursor与原current gate实际错误的等式后，完整sourcecaller抓出另一夹具问题：Root[4] RNG不是M1 foundation，合法D90仍保持Active。原new_m1只令前三PM/MM/Audit为foundation，原Root termination state仅foundation loss才进入Unhealthy；不是原current健康授权漏门，也不能把全Root死亡一律判Unhealthy。该完整轮RC101、1577PASS/1FAIL/5原ignored/0filtered，478.249s；actual71140496B SHA256 `d3447aed0defa6c26c508e371e549c865d027c7a6d7ed79c3862e1420b19b114`，713源/公开v8输入/opaque metadata保持。唯一panic是对原Active gate错误的expect，证实非foundation选择错误；保留完整终态后才改。v5使用原root_is_foundation getter核RNG[4]为false、Audit[2]为true，实际先RNG合法复合D90保持Active/healthNone且原Runtime Rootcursor skip/表不变，再Audit真实复合D90进入Unhealthy、原failure index2，valid child cursor与MAX均精确同原health错误；没有手写health或更改生产策略。v5候选2PASS/1581filtered仅诊断。

## 最终同源完整门

不得用filtered候选、仅default/formal编译或旧Foundation成功替代本片新SYSTEM9实际联合。default/formal完整Counter直接对已验Core v2的1186/1568条；两个新case只在source-caller-host执行。完整whole lineage从Foundation-v2已验1573条，加Core八条PASS及本Runtime两条，预期1583总/1578PASS/5原ignored/0filter，不能把失败v4当旧成功baseline。

复用原v8配置前，Luna独立核13个Native Root ELF、两local Kernel profiles、Boot ELF及14份原Root/Boot .d，与原receipt逐份匹配；本Core四源与Runtime三源都不在复用Native/Boot依赖中。旧Kernel两depfiles明确包含变更路径，旧两个Kernel ELF不能称当前产物。本片实际编译执行当前Host Rust，原manifest/opaque Source/seq1明确标作保留v8来源，未fresh整producer/SP/Source/Guest。

RV64 v4实际2598函数在17个panic Location标签对应重命名后body逐字等Core；17个Location同file/len/column仅line+59，2598 frames及所有direct call/tail名单、25重点facts/7layouts精等。新Runtime入口和Core三方法未发射，成本未测，不能记零。没有本片current linked Kernel/53或未来Native22 caller预算结论，不继承旧门。

后继真实operation/SDK/caller一并Native22，长期PM custody、Unknown exact retry、健康代单目标bounded progress、完整有界DeathJournal先接收再exact ACK、Assembler持久consume仍开放；生产Source/Boot/Device transport、完整第7/8、Guest/F1/F2/M1继续开放。当前源码冻结运行期间不改，实际产物和回执先保留再清理结束的owned Cargo缓存，不读/hash opaque Source/raw/私钥/private handoff。

## 独立文档债务

`M1-ROOT-HEALTH-DOCS-01` 单独开放。旧 [startup-and-exit](../../../../docs/architecture/execution/startup-and-exit.md) 的 Active root death/任一required root条款、[process-manager](../../../../docs/architecture/system-services/process-manager.md) 的部分恢复表沿用C3/C4 Strict概括；现权威 [M1 runtime composition](../../../../docs/architecture/lifecycle/m1-runtime-composition.md) 与 [D139](../../../../docs/decisions/D139-m1-runtime-composition.md) 区分Foundation PM/MM/Audit和WorkspaceSeed。原M1 policy/mask、topology v3与Source policy绑定保持；Root[4]死亡合法Active，不为旧宽泛表述修改生产策略。该债须另片澄清profile/required/Foundation/seed边界，当前不改两篇架构正文、不增兼容分支。本片只记录，最终review账本将另列[ ]。

实施连续性见 [handoff](../handoff-20261017.md) 与 [Core](20261018-ordinary-pm-discover-core.md)。本轮实际公开证据根为 `target/evidence/m1-20261018/ordinary-pm-discover-runtime-v1/`。

### 已完成公开门的精确记录

- `before.json`：124062B / `d06dbd446d28f66687b3481eb54ab021ab4d0863baf484db2048475946c4c39e`。
- `task-registration-v1.json`：433B / `8a3325558c7b0c02ca2f8c5fa0b9a826bab1b58f2bc5a7c438b57a1f167ae2e4`。
- `source-final-v1.json`：118084B / `fc773acfcf879bb15940a5aae98b4aba0f0c2d03c9027114cec8683963c7f1ec`。
- `source-final-v1.patch`：25772B / `36d2ff837128096d47775f376b82da17bd70e8665f66474faf8c708b7df9dd88`。
- `retained-v8-inputs-luna.json`：103841B / `97b638e1271bb5e4069777d21e58de2187ad39053feb961491d2b763fb4d9309`。
- `default-v5/receipt.json`：906B / `2616f6fbb9bc71d2fc794398574a2c0adfb9e75eae058eaae9cd91668efab8c6`。
- `formal-v5/receipt.json`：903B / `0a261311aa9cc7e274a9687e2e2f9ce0050c12abf2354905eba506a206d80524`。
- `host-c4-v5/receipt.json`：494B / `dd9b23f8a7fe9f2423a9016913ec26bea995e608890c08f1b2e90806ee6376ac`。
- `host-c4-v5/actual-metadata.json`：521B / `c437f42f7a36e0293ca261f1e654f5a0a818d3862eebd01afee438826b8049a7`。
- `rv64-c4-v5/receipt.json`：808B / `d9791be503b8e2671437a5a01ae3b3c56e71b934c3d9ecbc77f17a963289a3c5`。
- `codegen-v5/receipt.json`：1491B / `dd87007dee2fc36fc66f512d8441cd5f5cf80221cb42e211b5270d6d050870fb`。
- `emitted-comparison-v5.json`：1026B / `9655d85ebc00f15272933d3728fa6bb3aaf80898edce659f999540ac6a412cb4`。

default1182/4原ignored、formal1563/5原ignored均0过滤，沿原完整roster执行；v5各1.808/9.971s。两者Cargo fresh=true，actual分别44653872B SHA256 `b818f4f306bde6916f1d4869bfa9df1c6c6e837c4de48eb59b71d3458fd1b079`、69764528B SHA256 `e6f474102f3b5a2cf5d95314dab5ed26fd563801e6314bc1e02e4f48ef816929`，与v4逐字同；不能称重新编译。原两Runtime新case不在这两个配置执行。

Host单C4 0.139s和pinned单C4 RV64 0.211s，均RC0/Cargo fresh=true，保实际rmeta9797863B/`fb92463456201d8c98e271db091cb2ee0f507dd42723cd3fa8b01b24b52a36ad`及10364574B/`97cae5afd2d17cc572f4cb0abf8e24d250249e923eaf675cc88f58a29df5e4f4`。原Host receipt不带exe，另从真实compiler-artifact路径保留rmeta和映射；原回执不改。

最终RV64 release lib在清理已结束的Kernel release package后实际发射31.440s、fresh=false；ASM17415750B/`6755dfb694bfc60b625d629406108ae33dc6163e2e4773f0d79c07ff3e9efedd`，LLVM58274593B/`c169ff04d1c6a979a125c7045dec59f681fb96fc81da7dd83a984ba7e1b145ed`，与v4及其独立规范化分析逐字相等。仅此前已发射body/frames/calls/layouts结论，不称新入口零成本或当前53门通过。

### whole-v5 完整执行终态

最终whole-v5为RC0、1578PASS/5原ignored/0filtered，462.152s（harness461.36s）；全部713公开源、保留v8公开输入与opaque metadata前后稳定。actual71160480B SHA256 `b7aeb8c0aff1d9022f553a6eda46ecee5e5b0c7bbfe738ba8605882f2802bccc`，Cargo fresh=true，与v5候选同binary，但本轮真实完整执行全部1583条而非只编译/过滤。两新Runtime case均PASS；原case体/属性保留，文件顶部原边界注释由一行更新为两行，不能称整个旧prefix逐字相同。

- `source-caller-full-lib-v4/receipt.json`：1085B / `d75db2d428fda458330963a28114edb0aaa9f6c34fbb03d5910acfac8a46b023`。
- `candidate-diagnostic-v5/receipt.json`：719B / `8c9b42fe20c9c0ec3c9eaf2911597c0b5fcc87f070239a05e0c0e73c5dc9a2a7`。
- `source-caller-full-lib-v5/request.json`：125086B / `d11b26e17801a8689c22af5d11fa4f0f8f9a09a6ac3001e7f82c239139bd8894`。
- `source-caller-full-lib-v5/receipt.json`：1078B / `f5ad8d064f2d901a8ef41235df47b009911d5fcb68404616db13e9f96741517d`。

独立Luna终态报告 `inventory-final-luna-v5.json` 为 19226B / `ceec658a3c09089ee4a98a17743a9b491e8bffad0a0fb175195b58b5463dd10b`。完整Counter精确等于已通过Foundation1573加Core8和本片2；旧条目/结果/ignored完整reason/3 should-panic及多重性全保留，default/formal分别1186/1568也与Core精等。五门request、receipt、stdout/stderr、实际记录产物和当前713源逐项匹配。这里只关闭本Runtime授权联合前置，不关闭Native22/PM完整交付或M1。
