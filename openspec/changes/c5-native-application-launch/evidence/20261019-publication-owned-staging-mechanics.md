# Publication-owned initial staging：机械事务前置

基底 `9b8445db38ed77f367990db96f5008a9ff5b9d1f`，归原 C5 2.1/F1/F2 initial capabilities、2.1y.3 与 handoff 的 source/coordinator 责任。不新增任务ID或勾选，不签 M1 完成。

## 实现

沿[已有合同](20261019-initial-capability-owned-staging-contract.md)第2节，补 publication-owned source/target 的原表机制。owned ProcessSelf 和 Handles stage复用原共享body；source只取真实publication slot，不复制表、不以mem::take移动生产真值，也不加owner表、registry或journal。新Stage/Commit要求Live owner；Close仍允许exact retained ExitPending/Reclaiming owner做cleanup。

fresh要求target quiescent、pending0且source未pin；staged要求exact owner/coordinator、唯一occupied控制Permit/pin及完整source-target operation集合。ProcessSelf、Move、Delegate分批进入隐藏target，原授权、bounds、容量与LA/parent staged账保持。失败批次不改已有成功批次。成功Commit用原pair publish，Move消耗escrow、Delegate引用归target、SelfStaged公开，再unpin/一次结staged账；Process Live和Thread Ready沿原顺序，缓存fact不重复发布。

原coordinator单plan回滚提取为共用不可失败步骤，owned Close与Commit内在失效均通过真实ObjectAccess恢复Move原raw/generation、释放Delegate新增引用、清SelfStaged。原StartFailed/Wait终态和typed观察释放保持；关闭Consumed观察不撤Live；draft退款仍等实际target物理finalize。

creator原retained-space只读body共享精确coordinator投影。旧入口固定None，仍拒staged；新owned机制先核完整custody，再只接受None或Some(exact owner)，None不作通配。Runtime两处Close调用仅传同一真实Objects，cfg测试仅作必要参数适配。

共7份源改动，其余707源、19个列明的PM/fresh/reserved/readonly子段和FormalRuntime生产prefix、asm逐字保持。最终完整after以final-engineering候选的actual_after_path及v1→v2→v3链为准；其两个expected_path指向v1历史快照，不用它们证明最终字节。

## 实际验证与失败历史

三个Kernel完整profile合计4411P、14原I、0F/0filtered，3个实际测试exe；旧Counter、ignored理由、shouldpanic和次数全部保持，formal与SourceCaller各新增固定3个Core方法。default实际编译/运行发生在v1；后续只有c4 test的6处unsafe参数和c4-only transfer末尾测试修正，因此按实际features、exe/.d和完整方法cfg作有界投影复用，不能称fresh final-source default。formal-v3与fresh SourceCaller-v3均实际重新构建并完整运行。

| Profile | Passed | 原ignored |
| --- | ---: | ---: |
| kernel-default | 1196 | 4 |
| kernel-formal | 1590 | 5 |
| source-caller | 1625 | 5 |

新增3个方法覆盖actual World表的Self/Move/Delegate多批和publish/replay、权限/slot/budget/foreign-operation零效果拒绝、LA或source期限失效/撤销后的Close和Commit回滚、真实Buffer引用与draft账。coordinator测试先用原closure完整预检两child并pair abort，之后无staging才单独进入原generic D90；source drift仅证明原owned Close旧whole-source快照拒绝合法Delegate源关闭造成的变化。它们是两阶段Core机制证据，**不是同一原子staged D90、canonical PM/MC或Guest**。不新增retain失败backend或拿旧external分层测试冒充本world实际注入。

失败历史完整保留：formal-v1编译RC101（6个新Objects参数缺unsafe块）；formal-v2原1587方法通过、新3方法失败（drafts_remaining/LA撤销世代的oracle错误，以及generic D90在closure前拒未发布staging）。最终只改这些新增测试/参数，未放宽generic生产gate。原scope的整组generic D90假设以实际失败更正；该独立组合限制记录为边界，本片不另修。SYSTEM9-v1在Guest前拒绝v1产物对v2源码的provenance漂移，producer-v2在编译前因原target目录必须不存在而拒绝。没有改checker、completed或source map绕过；最终producer-v3使用空独立cache和最终raw源码重建。

最终fresh原producer20calls/Native13全部通过，原15executions、188inputs=185公开逐字核验+3opaque仅stat；各139outputs/13projections保持原口径。双Kernel各54runtime+1bootstrap+1restore全过，14个原call-depth fixtures共8阳性/6拒绝；16ELF逐节实测两Kernel.text各+8576B、.bss均30908416B不变，其他逐节差异在原receipt。runtime最大248416≤507904，bootstrap SYSTEM64192/NORMAL64032≤65536，restore0，未抬预算。strictSYSTEM9实际21events、9 canonical Ready对、同frame/PC+4、restore/finish，GDB/QEMU0且无timeout；只签既有Root Ready回归，不能签ordinary/PM staging Guest。

## 证据与磁盘

本地唯一索引：`target/evidence/m1-20261019/ordinary-owned-staging-mechanics-v1/`。最终产品：`/Users/lordcasser/workspace/scriptos-artifacts/m1-owned-staging-9b8445db-20261019-v3`；SYSTEM9：同目录前缀`m1-owned-staging-9b8445db-system9-20261019-v3`。原v1产品和所有失败request/log、原/保存exe/.d谱系保留。

- 最终7源候选 `final-engineering-candidate-v1.json`：251586B / `fd288597cd1795d976806fbd3abea5cb333de37e0a61c1e526710dc77e794dfc`。
- 完整源码patch `final-source-whole-v1.patch`：68299B / `60785c79d2035e92c3cdf25ef5e26bb0aae53176bdd3de8a22a4d12c1962fb1c`。
- 执行索引 `final-execution-manifest-v1.json`：309096B / `52dd7380497152ff26f6bfab4686ebaa7316a99fd224fc345d3c5d09ccefcc51`。
- 完整rosters `full-roster-audit-v1.json`：1614B / `f2930a3496d7305d13aebd29c371da75fdd69211519752a514d4c993787def84`。
- default cfg投影 `default-cfg-projection-v1.json`：4904B / `aff2b8a49c3246357868de14af46c46b3afadf0cd8fee9f33005c79d443d67ae`。
- 最终SC `source-caller-full-v3/receipt.json`：191442B / `8c4d9d1ed1f5df9f298110cae639d69cac6b7ff824b9fdd458ad9993bee4da12`。

全部作业结束，root/reviewer在原cache保留时分别重核Native v1/v3各185公开输入、188项before/after及3opaque stat、实际/保存的3个最终测试exe/.d。原lsof空后，仅按另审精确提案清本片两Native cache、Host cache和Cargo home，共4428184037B。每侧68公开cache输入转历史，117公开输入+3opaque stat、产品/Source/raw/证据及所有saved测试exe/.d保留；global registry/git symlink目标不跟随、不删除。以清理收据和删除后保留审计为准。

agent未读取/解析/哈希外部opaque Source/raw/private handoff/私钥、Guest argv/env/provision或私有layout字节；仅原producer、编译Rust和原verifier内部消费。

## 主链接续

本片没有接M1 FormalRuntime PM专用Stage，也未开放pinned admission；原fresh Move、首Acquire、c7 fresh PM children/Boot barrier和reserved失败门保留。通用main/trap外部Stage路由原已存在，本片不改它。没有真实Namespace/provider grant或满足EntryContract的Native launch consumer。

下一片按原合同直接接真实PM Stage、Commit admission与联合死亡事务：首effect前认证ordinary+Boot全集、nested fresh、原MC/AS/Wait/provider和source回滚后视图；恢复的Move必须进入同一次PM Term附件，Delegate经真实Objects释放，最后才freeze。三入口同片开放，不能先松门再依赖late Close。该after→freeze→当时真实final-table的关系保持，历史Term附件不用于二次release。

此后继续真正initial-capability plan、Namespace/provider、Guest启动/退出/整代回收。Required全槽/159 provider-owner-client-bulk/Device与HS、Unhealthy物理尾/持久journal/typedClose/行回收、父7/8/F2/DYNAMIC/M1仍开放。142个checkbox原字节/顺序/state不变；其余16项规范/合同不变。
