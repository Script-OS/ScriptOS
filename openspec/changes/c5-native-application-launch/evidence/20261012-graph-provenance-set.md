# 2026-10-12：完整 provenance 集合的 graph 校验

本片完成原tasks6.3（review v329）的有限core/Host/Native校验修复。原PackageRecord格式允许N份
完整512-byte证明按完整bytes严格递增串接，允许同key不同build history；每份必须
通过同一重算revision、独立当前epoch/full roster的strict签名检查。

原生产调用链为 `CollectedAssembly` 完整输入 →
`DependencyBindings::check_forest` → `DependencyBindings::check` →
`native_elf::verify_package_provenance` → 单份strict parser。
最后一步要求恰好512 bytes，合法两份输入因此被InvalidLength拒绝。
新MM library候选复用该链，也继承这个问题；它尚未接入实际MM消费者。

登记前672份语义输入、7个自有路径与foreign22冻结于
`target/evidence/graph-provenance-set-registration-v1/before.json`，115874B，SHA256
`ed53787007922a8b61d73bc66d59a72ffed29e4347e2b0f821883ac4bcae8881`。
joint7已精确保存并恢复HEAD `25c32803`基线，suspension receipt1462B，SHA256
`f58691a21e5f1c604a297717d7ff805ded1b8a4a965dcf17d9ceaa298eb5a294`。

实现范围为原core `native_elf.rs`、`dependency_bindings.rs`和原packaging真实Native
graph集成测试；文档仅本change tasks/design/implementation-plan/本证据。
集合检查返回unit，不铸造aggregate fact，不复制输入，不新增owner或运行权限。
先在真实非空两包图与canonical forest覆盖同key多history，再验证第二份错误、
重复/反序、epoch/key/revision、空和非整份拒绝。Host与实际Native门按新source回执
分别陈述，不拿旧Native104或Host library成功代签MM/AS/Source lifetime。

当前Native17/MC5/SystemMemory4/MM Entry v4与原预算不变；parent3a/F1/F2/M1开放。

## 实现与 fresh Host v2

原core增加`verify_package_provenance_set`：完整self-content与revision只在本入口
重算一次，借用原blob逐份strict校验完整512-byte边界、严格顺序、当前epoch/full
roster和签名；返回unit。原`verify_package_provenance`仍返回该单份的fact。
原graph调用改为集合入口，无新增archive、owner、registry或运行capability。

新集成测试在原FULL/STRIPPED真实consumer/provider ELF和manifest上，为同一key
签两个不同history；独立完整graph和canonical forest均重建原两code-member闭包。
另覆盖第二份损坏签名/非零reserved、duplicate/reverse、空/截断/trailing byte、
当前epoch/空roster/撤销key，以及合法签名但wrong epoch/revision/key的整个图拒绝。
旧core在同一真实正向回归上实际red为InvalidLength：15/1/0，无过滤，收据2352B，
SHA256 `daaf0523b73b9bfa3a7bbdbf045bd293ce2390803bb8f624dbcd9285ebe07c31`。

freshHost v2绑定672语义输入、exact原core2和graph测试1变化，foreign22、工具、
runner/config稳定。无过滤执行dependency_bindings17/0/0，完整packaging35个
实际程序428/1/26，core11/0/0，services default316/0/0和c4 414/0/0。
共1186次通过、1次旧夹具失败、26次ignored；dependency_bindings又在完整packaging
执行一次，合计是执行次数，不是unique或wholeworkspace。收据45746B，SHA256
`2d48e340cb769c7c82bd4d269989b01226f3141a59dea071adae4a6e2c93f098`。
所有实际compiler JSON→retained binary/log与失败轮保留，不以Host代签Native/MM。
格式化只处理新插入段，使用本地实际stable rustfmt；nightly工具不存在的失败v1
无产品写入并保留。之后Native105同源producer/static/layout已通过，见最终验收。

## Native sort proof 输入重审

Native105 producer v2实际20步构建完成，187.46秒后原Stack/SP proof在system-audit
因`native_elf.rs`wholefile指纹变化拒绝，RC1、输入稳定，未发生预算超限。
原失败全部保留。登记`scope-extension-v1.json`及proof原件后完整核53项、50独立
路径，只有本片core2的原指纹变化；其它48路径、Rust原排序递归实现与输入界不变。
从当前native_elf去除新增set函数和Order enum后，原文件全文与before一致；
dependency_bindings仅一个callee替换。新增循环直接借用512-byte原slice、逐份
调用原签名校验，没有新sort、递归或archive；self-content的既有分配路径仍保留。

原count4096/65/2048/64/16384/2048及两种bound函数AST不变，只更新两个wholefile
SHA256。source-only重审receipt467B，SHA256
`18e4e63efd1cde235bce1c5c9bb738725435045852ff5226d376b47fe01cd841`；
当前proof13679B，SHA256
`79996477b8eb70623794da482f3042b3e60ca0855abdecf4ab99f5ef99e8cc4f`。
该脚本和shell一样单独作为verification input，不在producer的672语义source map。
因此所有Host v2编译Rust/fixture输入仍逐字相同，不声称另跑四semantic delta的Host。
fresh Native105 producer v4绑定这些相同672输入与新proof；setup错误的v1/v3也保留，
都未运行编译，不与v2实际失败或v4实际构建混称。最终Native/static/layout见下节。

## 独立 Native notes 夹具债务

6.3首次完整packaging测试执行全部35个程序，新集合正反回归通过；完整
`native_notes`有一项既有声明夹具失败，未过滤或当作PASS。v1收据39819B，SHA256
`3eb01acc1ac566baea90470677b8667715c0df73a517f9e14f9ad00eec3bccc7`。
Root精确保存audit3、恢复原HEAD25c全部672语义输入，再无过滤执行原
`native_notes`，同样4pass/1fail/0ignored/0filtered；收据2280B，SHA256
`5b76e0363d04a19a4e730592200195d6eb68ab7e62a85d7d54996c5a640927ba`。
随后精确恢复audit3，foreign22与index保持。所有失败轮和实际程序/日志保留。

原`fixtures/native-notes/build.py`在ABI note的服务需求字段填入平台Requirement v4
摘要`dec414…`（505-byte preimage），而原test manifest的服务mask为0。
`native_elf::check_manifest`按该mask编码空canonical服务需求表，经原独立
`ScriptOS Native Service Requirements v1`域重算，二者不符。producer字段漂移由
原task6.4另片修复；6.3不改该夹具或生产validator，也不声明完整Host全通过。

## 最终有限验收

Native105 producer v4原20calls全部通过，200.08448秒、RC0/source稳定。
producer receipt2287B，SHA256
`ed49de93c3e2f473298a5eacc2efa3b1c5a4d843d0ad8a9e0a3a526f7d06a659`。
实际13 Native roots的15次Stack/SP proof通过；receipt167709B，SHA256
`144fc4c9b68ffbd0078d18be4ba74c6647dda3b8b99404ba2bd80194ac00516f`。
SYSTEM assembler为115856B、Package为127712B，所有原approved几何和预算不变。
这里的13个proof roots不与17个actual compiler产品混数；没有实际Guest运行。

static-v1核两套kernel原各53结果、65344B bootstrap在原65536B内、zero-frame
restore及两个frame16预期拒绝，HS stack与13项对抗性测试通过。receipt12890B，
SHA256 `0905733e8b08216043ffe671c4654debc142edc8588f4cb66819208200908a12`。
同actual compiler只追加原诊断，完整7150 blocks与Native104 raw hash相同，
normalized rows也0missing/0added；layout receipt349B，SHA256
`61c332f7997f6b04a9809257ab92f6f51e58f3a02202822b1f6bebeb65aaa84a`。

Root有限acceptance receipt3562B，SHA256
`901390c3c9889233a1beb6fc1edbad05fe16f212e0542caec268269fc3d3940d`。
独立v330核所有Host实际程序/日志、原672基线失败、原sort闭包、Native105 v4的
185份公开proof输入/139outputs（opaque3只核metadata）、两侧kernel/HS及完整layout。
报告55045B，SHA256
`6b298304cb6eed18a4c512a2279838631099f79c1d39cfebc4a36aed61f75f09`，路径
`target/evidence/root-f1-boot-issuer-joint-review-v330/provenance-set-code-host-native-and-notes-fixture-debt-review.json`。

只关闭6.3有限core修复；6.4、完整Host、ordinary MM/AS/publication mapping/Source
custody/creator wire/fees/death、登录Native shell/apps及实际/app/deps和M1继续开放。
joint7保持精确保存，有限项授权交付后恢复。完整失败与成功轮保留，编译缓存按原
磁盘规则清理；删除缓存后的历史编译声明不等同当前可重跑全部compiler输入。
