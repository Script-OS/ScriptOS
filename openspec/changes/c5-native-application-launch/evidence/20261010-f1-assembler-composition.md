# F1 2.1.2n：完整 composition / Namespace / source Action 消费

## 完成范围

真实 Assembler 在原 Package query、NativeHeap 和独立机器批准链中消费完整 SOSNSEL2 ObjectId；按 source canonical revision 关联原 catalog 包，复用原 StateBindings、ExternalViews、完整 Namespace、with_checked_local 和 NativeLoadPlan Action checker，核 exact selected target、EntryContract 与 resources。当前批准 kind 为完整 sole-local SYSTEM window、全部 canonical PackageInput 属于 owner workspace/user=None、完整 state/external 空集。

本项只关闭这个静态 consumer 接点。完整2.1.2、获批准的持久 Assembly/exact target、闭包强引用、当前 grant、LaunchAuthority、NamespaceHandle、MM Prepared、普通 Start、NORMAL、F1/F2/M1仍开放。本轮未运行同盘重启。

## 同源输入

独立 machine、原 Profile/RootImage/final Manifest/StartupData 批准同一完整 selector：SOSBSRC3/revision3/496 bytes。原完整 owner 区域结束于456，后40 bytes为固定 kind、六个零 reserved bytes 和完整 selection ObjectId。readonly metadata为720 bytes，provisioning prefix为600 bytes；SourceNone只认完整496-byte全零。旧 framing、未知 kind、零 pin、reserved 残留拒绝。

完整原 SOSNSEL2 ObjectId：

`7184658a07384c9fd1ac94425697bde00d8dbc36d242438130d9c973de74e032`

原1004-byte SOSWSEL2 fixture不变，其 ObjectId 为 `49b7d769299fb994107ffeeea5ba543c228c43f9a2c4cf3638229cafe200271d`，payload SHA256为 `847a9d50a29e06e347602933d57473bd8dc20147474eaad61f26c26fbdd49102`。它与8MiB的 `assembled/source.bin` 容器分开。原 pin probe用占位66触发的RC101保留为失败；从原完整 producer checker导出的实际完整 selection pin与随后机器 literal逐字一致。

成功bind原outer end后、首次覆盖private scratch前保存source。owner-page借用不跨分配/MM trap；完整重建、临时值drop及原末次Clock核对均受同一end覆盖，collector drop后才clear。原64×32KiB arena、32768调用界、deadline、每请求cleanup界、C4 backing/per-root/VM及全部栈预算保持。

## 实际验收

| 门 | 本轮实际结果 |
|---|---|
| Host v4 | Shared626、services398、packaging423、kernel1256；合计2703 passed/0 failed/30 ignored，82 suites、79实际执行binary |
| 原 producer v55 | 20产品calls/17 artifacts全部成功；638份源码与Host v4/Source84相同且结束后稳定；外层RC0/202.004秒 |
| mandatory Native13 | 原15次执行全部通过；SYSTEM Assembler118064、NORMAL117968，原各自131072字节上限保持 |
| 两侧kernel | 各51 roots通过；bootstrap64272/65536；原restore-prefix为0，仅改SIZE16的同图负门拒绝 |
| HS | 原峰值123552/131072；13测试、56负向变体通过 |
| 原strict SYSTEM9首次 | RC0；21 events、roles1..8/11的9个canonical Ready Success，同一saved frame/PC+4，额外post-nine restore/finish；inner613.466秒、outer615.804秒，原1800秒预算 |

原strict driver SHA256保持 `87552d4edcbe63081a79da5d3ed785b59a96cdfa981110664baa0c497dda9426`。Guest receipt为19899 bytes，SHA256 `ca01ddac170b376f8d887a9d1d354f1649360e0fc9393b9d9f376ba65a158497`；outer receipt为2786 bytes，SHA256 `9d4c9b88b3a71edb893103986f96005297ddc1dc70a88203da4dcc694e33d2f0`。停止盘96MiB在E留存，SHA256 `55843de632b0b342cbfd49822231329636da9bce83326cad341457ec1103a6ca`；盘payload不进入提交归档。

原Host负门覆盖：source/canonical revision与不同catalog次序的关联、另一合法signed provider的错revision、错误Namespace workspace/state/derived self、direct Object data与mount在空external kind下的拒绝、错误Action/Entry/resources、成功bind后source校验失败清理和bind失败不清先前binding。真实额外reverse-client语料保持provider aggregate/effective及owner SOSWSEL2相同，完整SOSNSEL2改变，并被独立完整pin拒绝；该User语料只证明完整window pin，不批准当前SYSTEM kind。

Native proof receipt为195336 bytes/SHA256 `99e5827738853c3043de93294d3d544edb00ebf8f77384478e9be4093302dcd3`。最终Root terminal实际RC0，`actual.json`为10277 bytes/SHA256 `ee8258a983f55a7b6dec9e97f6541e8eb046da77e4220d80a89aade878790da1`，11591项实际payload bindings全读回；只接受本有限项。

## 失败与必要修复

- Host v1：2473/1/26，唯一失败为旧fixture仍断言metadata680；仅修为720。Host v2、v3、v4均为2703/0/30，原失败记录不改写。
- Native53：原16个call receipts，prepare-kernels拒绝SYSTEM Assembler root8。实际readonly720匹配；原RootElf首错误为`UnsupportedProgramHeader`，dynamic表DT_RELA被原metadata-only whitelist拒绝。两组String formatter vtable形成8条R_RISCV_RELATIVE。`/deps`、`/data`两处改为等价`push_str`，原长度、段数、scope/grant/overlap检查和NoRelocations规则保持。
- Native54：20产品calls成功，第21项mandatory stack proof失败；首拒绝为未审计ContentMount递归sort。实际图另含原两个BTreeSet FromIterator引入的stable quicksort/drift多函数环；原AWK只处理审计self recursion。原两个标量key集合改为逐项insert，集合及有序Coverage语义保持。Native55实际图中这两条stable sort路径消失。
- 只新增四种exact type/caller的unstable sort证明：ContentMount≤65（quick13/pivot2 frames）、provider rows与每provider clients≤2048（23/3）、instance ordinals≤64（13/2）。完整原MAX/module/Cargo输入逐文件pin；实际8个typed recursion符号核界，8个wrong-caller变体拒绝。原4096/16384/Audit2048界不变，未知排序仍拒绝。没有新增stable SCC证明机制或放宽栈预算。
- Root诊断/保留工具的路径、schema与预期错误按版本留存：Native53公共RootElf diagnostic实际首错误成功执行，旧wrapper错期待RuntimeRelocation；Host3 cleanup-v3错指不存在owner-host-v3，在copy/delete前失败，新的v4修正；其余旧失败保留，不重跑原runner。

## 留存、提交与磁盘

E根：`/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1`。保留各代Source638、原命令/工具/环境、实际Running binaries、compiler artifacts/metadata、ELF/include/contracts、Native proof、两侧kernel/HS门、strict事件和停止盘事实。私钥payload不读取或归档。

当前Host v4保留79执行binary、118依赖、391metadata后精确清理target；Native55保留原全部产物及68个实际Host proof依赖后清理target。连同pin probe、Host v1–v3与Native53/54，共移除自有编译残留9,688,636,622 bytes。留存及清理后protected facts稳定，其他actor目录不清理。

完整payload与既有11份归档逐body/hash/mode/CRC/EOF核验后去重，分片≤40MiB，路径/成员/ref见[有限归档manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-assembler-composition-manifest.json)。`.raw`只记事实，临时整包在分片验收后移除；旧FAIL、旧receipt和先前owner/graph归档保持原样。
