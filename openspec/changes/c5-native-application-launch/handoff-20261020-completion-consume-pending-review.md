# Oct20 Completion consume 会话停止交接

2026-10-20（Asia/Shanghai）。用户要求保存未完成工作并停止。此文件及当前实现作为 **handoff checkpoint** 提交到 `codex/completion-consume-handoff-20261020`；不是最终review批准或M1完成声明。基底为main/origin main `44f1e2e62648a36dd202dcfed93b287a5c5e22ca`。

## 当前实现与完成的执行门

沿原task174 `ORDINARY-DYNAMIC-COMPLETION-ACK-01` 的正常首ordinary子片，已实现PM service revision3 Fetch/Confirm、480/480/320三块完整1280B Completion、原domain4 RawStore ObjectPut/retention Ref/exact Head CAS、Confirm后PM原local Coord typed Close、清原journal/cache行与有界迟到确认隔离。保持32行、Kernel ABI25和原预算；unknown保原call/custody，没有自动respawn或跨boot exactly-once保证。

- 原6组whole-lib Host：3957 passed、0 failed、10原ignored、0 filtered；旧roster/属性/理由/多重度保留，新增18项。Source profile 1636P/5I。同World/cache<32>真实Published/D90/完整读取/ACK/typedClose顺序33次，row0序号1..33；原Audit消费者取出66条严格递增记录，creator观察句柄/LA显式关闭。这是Host工作负载，不能冒充Guest自动重启。
- 原4个fixture producers、17对、原83path corpus已完成；dirty32。原catalog helper更新4个derived bindings。Root3受限fixtures仅stat，由原compiled producers内部验/hash。
- Native-production-v4原20calls/Native13实际PASS，232.003s；nightly-2026-07-20。原双Kernel各54runtime+1bootstrap+1restore、16ELF预算门PASS，不抬预算。
- Python final v5：sort12 + verifier71 PASS；原70 AST方法保留。两个observer Python不在原Rust `.d`中，Native719逐项保持；Host整体执行后只有这两个Python输入变化。
- **fresh Guest-v5严格PASS**：wrapper283.606849458s，原300s门，GDB0、非timeout、inputs_stable。9Ready/9Reply；Namespace41calls/2wait；Completion126calls/22wait；首child完整退出/PMACK→持久Head→Confirm→原Coord Close→后继Empty Fetch→同PMRestore。原receipt126311B，SHA256 `cc1f7d7d6050033c96e35ca09d2b23df50f8e65386110ff94b4a039ddd158bf5`。
- 9份有限状态文档已写回；原142checkbox状态与task ID保持，task174仍[]。两OpenSpec strict、public diffcheck、3新文本文件与7新增本地链接检查PASS。

## 尚未完成

1. **独立最终review签收仍待完成**。现有review chat是“Review 实现并按 OpenSpec 立项”，thread `01a0fc6f-49a0-7f21-a9ea-3c5234f282c8`，host `local`。此前已独立核Host/Native/资源及observer各窄修正，最终65文件/730输入/实际Guest5/最终文档的结论在停止时尚未收到。不要把本checkpoint当最终验收。
2. 当前65文件候选原本尚未commit；本次仅因用户停止要求将其一起保存为handoff checkpoint并push新分支。最终feature commit/合main须在后继核对当前分支与review结论后处理，不能称main已交付本片。
3. 父task174真实profile日志满/完整Unhealthy尾、生产provider/sticky/owner-client/bulk/activeDevice、父7/8/F2/DYNAMIC和完整M1保持开放。
4. BP2/BP3仅做只读盘点，没有实现或改动。优先继续主链，不穿插非必要局部债务。

## 冻结与证据定位

本机repo `/Users/lordcasser/workspace/projects/ScriptOS`。
本机证据根 `target/evidence/m1-20261020/ordinary-completion-consume-v1/`（ignored，未随本checkpoint上传）。原产物根前缀 `/Users/lordcasser/workspace/scriptos-artifacts/m1-completion-44f1e2e6-20261020-`（本机保留）。跨机器接手先拉取此handoff分支；本机证据不可用时不能声称已独立复核这些执行门，应在原工具/同源条件下重建所需门。

- `final-candidate-v1/index.json`：22509B，SHA256 `9e61502c5c294194aa6766e22c93f8093cd4b7df9378e6cffba2cbc577b9029e`；65candidate=33scope+83fixture中的32dirty，source/candidate730，Native719精等。它固定**本handoff文件和checkpoint commit之前**的HEAD/index/status；checkpoint只加本文件和Git元数据，原65postimages保持。后继不要误将预提交Git pin当当前HEAD。
- `native-production-v4/receipt.json`：1446B / `3b681c71a30257cc99270fe94e47741e92a1d369fb2a0e5f0f17187f30daaba5`。
- `host-full-v1/receipt.json`：1396495B / `15a23c290a6de668214ec2a16cc22605960745e2d179f57c72db19a2ed526e61`。
- `resource-gates-v1/receipt.json`：167122B / `c125cd897b201941d002a238291d9432bbabe2bb55285e9a0bca3599d792a513`。
- `observer-integration-v5/receipt.json`：1322B / `4e8708cbebf21355085ec54d0119b44e8442998df085600e9c35a6194aba93e4`。final verifier183140B / `f6b13497baf8aea08f25e09e4f80489cbea961122a7ad3f51ac287bc768350b9`，test137273B / `db5850dd52e237f01ee2796dbbe8b31165e3f14059e2e40bc1b6171d0438b706`。
- `python-gates-v5/receipt.json`：1199B / `43c7cfd050fd01d38895881e2c984a0f2f85f501fb45af900ed6cacd6793277c`。
- `final-docs-application-v2/receipt.json`：4244B / `3de6a17e8097d8d1a7f9ce36ce1c73b4961a8eaa4226963045934bf5767507a3`；原tasks.md mode0444在窄写后已还原。
- `final-validation-v2/receipt.json`：5156B / `fd682ee45e3a12cd18073ae27b21f6b601b2a6e4bffcc234dd4a628aa0249b6b`。strict中的原skip_specs INFO不等于新增spec delta验证。
- `lineage-receipts-v4.json`保留失败谱系；版本分层也在冻结index中。详细有限实现/成本/失败叙述见同目录已随checkpoint保存的`evidence/20261020-ordinary-completion-consume.md`及PM v3接口。

## 失败与观察器修正不可混写

Native1 selection/catalog拒绝；Native2 sort source pin拒绝；Native3 close_buffer runtime fn pointer unresolved-indirect；泛型Infallible函数项修复后Native4才实际PASS。原产物/失败收据保留。

Guest1 PM原Start Receive296B coverage误过滤，非timeout FAIL；Guest2缺PM事件/最终Restore，300s timeout FAIL；Guest3 PM Snapshot经过PM入口再fallback至MM basic，同一调用被双hook误判overlap，non-timeout FAIL；Guest4虽GDB0/finish，纯reducer错误要求无attachment descriptor offset=64/136，整体仍FAIL。正式codec要求0；Write有Borrow仍48。offset-only中间版只做公开trace诊断，未跑新Guest，且暴露Start恢复前provider已Receive会漏记的问题。

final v5在真实Start entry登记op/pair/原deadline E；Receive按三者精确关联，真实copy是zero4→body→joint commit后revision3；晚Start restore绑定Invocation并pop内部引用。Reply effect可先wake client，不能要求provider Reply restore早于client Take；精确成功Reply/完整payload与custody仍需验证。**只有fresh Guest5整体PASS**，不得重写Guest1–4结论。

文档应用v1被既有只读tasks.md中断，核7个已写expected postimage后v2继续，原模式还原；diff wrapper v1误把no-index正常差异RC1当失败，v2保原空stdout/stderr/whitespace规则。这些是wrapper失败，不是SUT回归，原记录保留。

## 后继顺序

1. 核此分支checkout/working tree、原65postimages与上述冻结，读取review thread最新结论；只处理实际必要阻断，完成有限feature签收/提交与推送策略。不要重复已通过的门，除非source发生影响或明确缺失证据。
2. 回既有`c5-service-startup-blueprint` tasks2.2/BP2：已有configuration v2与selection v1/128无权威codec，尚无packaging生产consumer，也未定义实际selection定位/原owner metadata publication接点。先从同盘定位、StoreId/WorkspaceId、完整closure durable retention与current committed eligibility出发接真实Assembler初始选择读取；不得把declared dependencies或格式正确当grant/闭包。
3. 再按tasks2.3/BP3接真实NoEnvironment ordinary SYSTEM loader、typed Ready/失败/退出观察，之后B3/B4 NORMAL、Terminal/VFS/Environment/Audit/admission与同一D4/F3/G1登录shell。现NORMAL source=None、with_source仅SYSTEM的门是权限边界，不可直接放松。

## 磁盘与保留

已移除三个结束失败Native Cargo缓存约4,320,908,377B，先保留982个.d/可执行文件142,383,365B，原Native产物/日志/收据保留。当前Native4与Host cache及全部最终证明仍保留；接手确认不再需要编译cache后可继续清理。停止时数据卷约511GiB used、1.3TiB available（29%）。不要清全局Cargo home或删除原证据、stashes、`.git/local-sync-backups/20261017-before-origin-main-3ee2ca16/`。

边界继续有效：agent不读/解析/hash keys、opaque Source/source.bin、.raw/.img、private handoff/私有Guest Rust内存布局、业务argv/env/provision；三个受限root fixture仅stat，由原producer/verifier内部操作。用户允许自行生成测试Boot key，不需要再询问历史私钥路径。

**停止点：用户已要求停止；除完成本handoff checkpoint的commit/push及告知保存位置，不继续实现、构建或追加测试。**
