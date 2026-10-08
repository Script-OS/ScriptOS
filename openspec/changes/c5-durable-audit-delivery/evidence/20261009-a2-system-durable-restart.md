# A2：SYSTEM首批持久交付与原盘恢复

2026-10-09，关闭tasks 2.2的有限SYSTEM合同。SYSTEM Audit v2使用原domain 5、RawStore operations及MM owner window；NORMAL持久通道归B3另验。A3持续压力/资源、A4业务cut、A5 TerminationFact及完整M1仍开放。

## 实现边界

唯一shared `SOSACB01` rev1批次：192字节头，最多99条656字节记录，本次65136字节/16页。按闭合创建前缀排序和seal，原ObjectPut提交后CAS Head，最终ReadRef吻合才exact ack。未知Raw效果停止当前路径；恢复只承认合法Head，不把未发布对象当checkpoint，也不回放业务。

Audit先CollectingReady，原只读DescribeCapacity探测成功后取得一个Ordinary owner页。Raw/MM post-Ready准入限定exact SYSTEM Audit v2；provider publication、profile、grant、custody和原Invocation provenance门保留。等待Raw/MM时，原typed WaitMany同时观察Invocation Terminal与AuditStream readable，将新记录Drain到固定2048-record spool未用尾部；封存批次和已保留后缀不被覆盖。完成仍走原WaitOne/TakeResult、deadline/cancel/grace/reap；满spool停止。kernel复用同一WaitCore及immutable Stream activation/live capability门。

## 实际执行

完整host-v17：2589通过、0失败、30 ignored，66 suites/64实际执行文件；kernel启用formal-m1。新增真实ObjectAuthority/HandleTable/Stream activation/WaitCore及两项公开WaitSpec parser门；未声称已测试整个ordinary复合prepare→commit表漂移。v16两项错误测试预期和失败输出保留，修正后重新执行v17。

实际producer-v8：20次调用均RC0、17工件保留，633项源输入与host-v17一致。签名source SHA-256为`3f3c0d38665fbe498c2d7774eed34ead6e909e86149be8fc9909739dbdb40673`，初始96MiB raw为`fefedbd59de7c8957c227da079a52274f478c09f307e3ed3ce4c8ce383742049`；Audit ELF为`ac4d3db85d323605d6a4561091d3604916ba440c8ea45a3591302d9c326ae08b`。原Audit ELF profile/window gate实际1通过；HS静态栈_start为123552/131072字节。这两门不替代整个kernel资源门。

以下五次guest均原工件、无超时、GDB/QEMU RC0、输入稳定。外部observer只观察原接口和规定停点，不改寄存器、capability或镜像。实际Raw reader使用原mount、authenticated Ref/Object tree、全Object record verifier和shared Batch parser，逐条解码全部99条。

| guest | 原持久点与实际回读 |
|---|---|
| guest-first-ack-v5 | 首次Seal99→HeadRef24→exact Ack99/inflight0；session2，完整99条。 |
| guest-before-head-v1 | 原CAS Head Start执行前停止，无Ack；实际HeadAbsent，anchor23。 |
| guest-restart-before-head-v2 | 原样复制上一停止盘；session3，HeadRef26，完整99条，previous为空，exact Ack99。 |
| guest-after-head-before-ack-v1 | 原Ack handler入口停止，无Ack reply；session2，HeadRef24，完整99条。 |
| guest-restart-after-head-before-ack-v1 | 原样复制上一停止盘；session3，HeadRef27，完整99条，previous为原Head对象`db37a010f4c150361ecc1bce7f68f60f104264c3b3cf3b926d93bb0c597cc64f@24`，exact Ack99。 |

最后一个恢复盘还按原Head的ObjectId独立查询其当前authenticated Object tree，完整验证旧session2批次的65136字节/16页/99条；逐条投影与停止盘完全相等。此模式返回`VALID_OBJECT_AND_FULL_BATCH`，不冒充当前Head验证。默认Head模式、HeadAbsent及缺失/非法ObjectId反例也实际通过。

## 重启检查与失败记录

v9 observer错误把原可变BootControl页包含在不可变prefix内，首次restart-before-head-v1在准备阶段拒绝，未运行QEMU。v11改用source-bound外部checker，从实际generated Manifest派生完整启动前缀`[0,68157440)`；仅允许两个原control页`[4096,8192)`、`[8192,12288)`变化，所有其余prefix和完整签名slots逐字节相等。控制选择、CRC/state、slot header及source认证均复用shared codec、Manifest policy和公开trusted roster，不引入私钥解析或另一套wire。

checker实际Rustc RC0；baseline、两个停止盘三正例及非control prefix改动、签名header损坏、双control损坏、截断盘四反例均符合预期。v11绑定准确checker源码/可执行文件、generated Manifest及全部稳定compiler inputs；实际编译环境include路径和shared extern也与收据一致。每次重启保留prior盘及其receipt哈希，driver在QEMU前校验复制盘SHA完全相等；没有另造、修补或重新签名恢复盘。四个owned负例盘验证后清理402653183字节，哈希/日志保留。

## 资源债务与未完成项

另执行原formal-abi的kernel callgraph/depth代码块：bootstrap64272/65536；51 runtime roots中50通过，唯一`formal_progress_generation_exit_rust`为529280，超507904预算。D130扫描frame488848是主要来源；Audit Invocation wait27088、Stream19104通过。该失败按A3单独记录，未提高预算；本次A2不能签署全资源或完整M1门。

首个ack停点在返回用户态之前，因此不证明同stream后续spool retirement或两轮持续交付；持久写新增的维护记录也不视为已确认。没有Pkg/Assembler全部Ready、NORMAL路径、压力暂停/低水位恢复、满盘、A4业务cut或A5 durable证据。v4及更早失败保留为历史诊断，不能代签当前实现。

## 可复核归档

同目录的`20261009-a2-system-durable-restart-manifest.json`列出每个成员、压缩流及分片SHA-256。`20261009-a2-system-durable-restart.tar.gz.part-*`是同一个压缩流的连续分片，每片最多40MiB；按编号拼接后以tar/gzip读取。实际封存时重新核对原文件和流式回读全部成员，不以receipt引用冒充已归档blob。归档包含当前源、实际host/native工件、五个原盘与回读、observer/readers/compiler收据及本轮失败诊断；公开构建身份收入，外部private DER未读取或复制。

外部原证据根为`/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1`，核心汇总为`a2-critical-point-summary-v2.json`。native-v8 owned Cargo目录在17个实际工件身份和固件检查后清理1597712739字节；固件及他人的目录未删除。
