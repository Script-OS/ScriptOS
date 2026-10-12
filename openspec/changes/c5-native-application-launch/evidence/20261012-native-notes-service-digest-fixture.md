# 2026-10-12：Native notes carrier 服务摘要夹具修复

本片实施原tasks6.4；6.3已独立提交并push为`393f5166`，joint7仍精确保存。
原HEAD25c完整native_notes独立4/1/0复现表明，失败与6.3核心修复无关。
`build.py`将505-byte平台Requirement v4的摘要写入`service_requirements_digest`，
原测试manifest的service mask为0。validator重算空canonical服务需求表的独立
Native Service Requirements域摘要后正确拒绝，不能放宽该生产检查。

实施前冻结7个自有路径、完整672语义输入和foreign22于
`target/evidence/native-notes-service-digest-registration-v1/before.json`。
before为115823B，SHA256
`9b90bb3c3232a0ba4eb455bf1ee1787c2a82c2958c250ddf0c615efa2cac3f07`。
只修原producer的该空表digest literal，使用原LLVM流程在新scratch重生成两份
公开carrier，更新其身份与文档。不会手工patch ELF/note/hash或重签其它corpus，
也不改原Manifest fixture、校验器、ABI/profile、源码Source或runtime权限。

完整native_notes与packaging tests无过滤验收；原字段/hash/index、非空requirements
匹配及不匹配、dynamic事实拒绝仍保留。此carrier只验证ELF/header/PT_NOTE声明，
没有SDK startup实现或profile准入、运行/Guest或ordinaryMM/M1交付结论。

登记时尚未验收；旧失败、原producer和两份公开ELF已保存在before，所有新门另写fresh回执。

原Shared encoder/parser与`native_notes::service_requirements_digest`导出空表24字节，
与独立`SOSSREQ1`/version1/header24/total24/count0/record56/reserved0编码一致，
其Native域摘要为`ebbd52a281be4671003699a3b61e04637ea14c49e15d45aee21cca63868e61cd`。
推导收据486B，SHA256
`a5e8a157f94745f9ae3ad9079b3daf337ede7d07c62ceea7de17ed6c971126ab`。

原LLVM23.1.1 producer在fresh scratch重建与安装两份carrier；Root核二者长度均
不变，只在offset816的32-byte服务摘要字段变化，其余每一byte精确相同。
producer收据1077B，SHA256
`b9576ec8f6a1ba642c97e4d5a311ac904e3444992c329fe1ff707469c1e65caa`。
未修改任何production validator或其它corpus；这两个carrier仍不是admitted程序。

fresh Host v2完整native_notes5/0/0、native_dynamic8/0/0、packaging全部35个程序
429/0/26通过，所有原负控与6.3真实两包集合回归保持；RC0、无过滤、输入稳定。
前两程序还在完整组执行一次，合计442/0/26是执行次数，不是unique或wholeworkspace。
receipt42487B，SHA256
`97edd33bcb8183bcca3c737ad08c811b0f463bde619904fb3b4dd0a227c375bd`。
producer语义map包括fixture README，所以四处fixture变化、总672输入不变；
其它所有生产Rust/validator/proof/corpus输入逐字相同。v1错误地预期三处delta而
setup停止，未运行compiler，失败原件保留后fresh v2才实际执行。

Root逐个核actual retained binaries/logs、fullsource与foreign22；有限acceptance
2493B，SHA256 `0eb16e73c7cf8be1e4c3aaf6a89669f16011f939de1edbf8eb846fbd65c2d4a5`。
旧6.3完整Host1186/1/26保持历史失败事实；本片恢复的是完整packaging Host，
没有重跑或代签其它workspace库、整机Native/kernel/Guest、ordinaryMM或M1。

## 最终有限验收

独立v331对原producer单行修复、before/rebuilt/installed两份公开ELF、全部672输入、
三组37次实际test程序及每份retained binary/log/compiler JSONL逐项复核并有限接纳。
与6.3旧完整35程序逐目标、逐测试名比较，唯一结果变化是原notes正例FAILED→ok；
其它负例及26 ignored roster不变。报告53874B，SHA256
`875e2cc1a4db8632210458e4d492ac31151d473a062071ae28201b75555cf846`，原件为
`target/evidence/root-f1-boot-issuer-joint-review-v331/provenance-delivery-native-notes-fixture-repair-and-ordinary-mm-boundary-review.json`。

原tasks6.4按上述范围完成；最终文档门后独立commit、push。6.3旧失败记录仍保留，
saved joint7保持完整，随后恢复原MM联合实施。父2.1y.3a/F1/F2/M1保持开放。
