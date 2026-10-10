# F1 2.1.2o：真实 Assembler 的独立完整 owner 输入

状态：PASS_FINITE_ITEM。产品、Host、Native/static、原严格首次门和完整归档均已通过。有限任务只覆盖 owner 交付与真实 source 比较，完整2.1.2/2.1/F1/M1继续开放。

## 改动与边界

原 `WorkspacePolicy` 模型移到 Shared，core 原路径重导同一类型。唯一 codec 保留 SOSWSEL2 的 workspace/u8 isolation/u64 key length/key/11项u64 limits 顺序，最大169 bytes；encode 在写入前核界限和容量，parse_prefix只做 framing，原 deployment checker 保留语义判断。真实 fixture 的 SOSWSEL2 对象仍为1004 bytes，ObjectId保持 `49b7d769299fb994107ffeeea5ba543c228c43f9a2c4cf3638229cafe200271d`；其正文SHA256为 `847a9d50a29e06e347602933d57473bd8dc20147474eaad61f26c26fbdd49102`。8MiB `assembled/source.bin` 是机器容器，包含新RootImage后已变化，不当作该1004-byte对象。

独立 typed machine 在 ELF 之前提供 workspace、isolation、稳定 assembler deployment key 与全部11项 owner limits。BootNativeSourceSelection 硬切 SOSBSRC2/revision2/exact456 bytes；selected instance limits 继续单独保存并 fits_within owner。原 Profile/RootImage/最终Manifest/Ready 与 StartupData 核全部 selector bytes：readonly metadata680 bytes、provisioning prefix560 bytes，由原大小常量派生。Entry 的 compiled machine profile 全字节比较与 sealed ProcessSelf role/workspace 比较保持；解析不批准 owner，key的批准来自原 root/profile 链。

原实际 RawStore reader 完成精确 store/domain/claim/business Ref/ObjectId/长度与 terminal/custody范围门后，用同一无分配 codec 比较 source owner prefix。rehash后仍不相等的 workspace/isolation/key/任一owner limit拒绝，所选instance不能越过owner资源。SourceNone只有完整全零456-byte selector一种表示；旧272 framing、保留字节与owner尾部残留拒绝。此处尚不重建Namespace/composition，不认证named Action，也不产生Assembly、LaunchAuthority、MM Prepared或普通Start。

## 实际执行

证据根E：`/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1`。Root为本轮唯一产品构建、QEMU及Git执行者；审查agent只读核验自己的封存证据。

| 门 | 实际结果 | 原证据 |
|---|---|---|
| Host-v1 | FAIL，2465 passed/5 failed/26 ignored，47 suites/45 actual bins | `host-final-summary-f1-owner-v1.json`，Root99590d→575365 RC1 |
| Host-v2 | PASS，2698/0/30，82 suites/79 actual bins，273128728 bytes | `host-final-summary-f1-owner-v2.json`，Root8ec2ac→4fbc64 RC0 |
| Native52 / Source81 | PASS，638源、20 calls/17 artifact-bearing receipts、13 mandatory roots/15原proof executions | `producer-receipt-v52.json`，Root97b6ac→caf2ce RC0，177.322166333秒 |
| SYSTEM kernel | PASS，51项、bootstrap64272/65536、restore-prefix0及原SIZE16拒绝 | `f1-assembler-owner-kernel-system-v1/receipt.json`，Root9f74aa→ff2b0c RC0 |
| normal kernel | 同上 | `f1-assembler-owner-kernel-normal-v1/receipt.json`，Root175dea→ad6ba2 RC0 |
| HS | PASS，原13 tests/56 mutations、peak123552/131072 | `f1-assembler-owner-hs-v1/receipt.json`，Root90a4d1→d056e6 RC0 |
| 原strict SYSTEM9首次 | PASS，21 events、roles1..8/11九canonical Success Ready、同frame/PC+4及post-nine restore/finish | `guest-f1-assembler-owner-v52-first-v1/receipt.json`，Rootdcb570/session44523→347a46 RC0，inner628.7214995410001秒/outer630.781078958秒 |
| owner terminal-v2 | PASS_FINITE_ITEM，638源全文相等、352 proof bindings、67 bound producer inputs/88 captured guest facts | `f1-assembler-owner-terminal-v2/actual.json`，Roote9abc6/session29728→f492ae RC0 |

Host-v2四组分别Shared624、services396、packaging422/26 ignored、kernel1256/4 ignored。未把旧mem/runtime gates称为本轮638源的六组执行；这些代码和原资源界限未修改，历史门另由已提交graph证据保留。

Host-v1的五个正向Assembler ELF fixture失败是实际代际布局错误：selector从272扩至456，使metadata496扩至680，旧file offset0x2e00/VA0x1e00让最后168 bytes超出原唯一PF_R LOAD。生产只读门正确拒绝。Host-v2仅将fixture坐标改为原LOAD end减实际metadata size，并说明owner accessor批准来源；原LOAD/生产gate/额度不变。完整638源v1→v2只有 `assembler_root_tests.rs` 与 `boot_native_source.rs` 两路径差异，旧45个执行binary及全部原失败日志保留。

Native52与Host-v2/Source81/currentR的638源正文逐字相等。完整sort pin重审只更新实际改变的原core3 pins及Audit Shared lib pin，Native closure新增Shared原模型所依赖的5个文件；去除literal repo SHA pairs后整份脚本AST相同，原ipnsort/pivot、4096/16384/2048界与递推不变。原proof188 inputs/139 outputs/15 executions保留，外层完整source before/after及原compiled artifact链绑定本轮。未借用Native51的旧PASS。

Native13栈峰值仍在原预算内：SYSTEM/normal Assembler分别109728、110208 /131072；Package128080/130800，RawStore65472/131072。其他SYSTEM roots为PM11504/65264、MM20784/130800、Audit21840/65264、Block12208/65264、Rng12416/65264、Entropy12272/65264；normal PM11504/65264、MM20784/130800、Audit11408/65264。未修改stack ceilings或严格driver/observer/reducer/1800秒预算。

## 审查与失败记录

v158独立读取1478个物理输入，复核Host两代、owner完整运输、SourceNone和生产门；发现上述fixture错误并确认原Host-v2修复。报告SHA `00d745c56b130e1d2758083814698e4436ffd31b3328d8d5dd6690dc6a0a44d7`，Root完整保留7个原文件，receipt `e78a8f3b6d95d4d004723a5b12742df369e0625030636038e84abbdcc2144249`。

v159独立读取2641个物理输入，复核638源、实际20calls/17artifacts、68 retained compiler dependencies/734 metadata/1261 protected、Native13与两侧kernel/HS门；两个实际ELF的680-byte metadata均完整位于唯一PF_R LOAD。SYSTEM owner114 bytes逐字段等独立machine literal及真实RawStore payload owner，NORMAL全部456 bytes为零。原1004-byte对象正文在Native51/52完全相同；review未重跑BLAKE3/mount/ref准入，也未借静态结果验收guest。报告1612207 bytes/SHA `be8c4bc66d438c025860a83bd118d737ce939dd0fe5965f586b52741e0b5794f`，Root完整保留10原文件，receipt `958dc7fa183fd9c971f04186af5702ffbe7f6bb6a7d6e93b4ab7db699b1ff710`。审查者自己的schema/container读取失败原脚本和RC1均保留，未当作OS缺陷。

Root terminal-v1实际RC1（d1b4d0/session32820→f3095a）属于E验证脚本误用：手抄浮点literal628.721499541与原receipt的628.7214995410001精确比较不等。原strict guest PASS不变，旧runner及stdout/stderr冻结。新terminal-v2只改原guest/outer receipt SHA pin绑定并读取真实耗时，其他原门不变，实际RC0。terminal-v2实际记录27944 bytes/SHA `72d3092b1c23eb5ad474ff0a917381d580dcac50ed0c0d6ec631fe933a5888e3`；执行receipt `0eef63fa178a23bd8f599b9532f731c279a4f707336b69b5438f7a13710d26b1`。

v161独立严格首次验收读取2016个物理输入，原82b20f RC0，638 current/Host-v2/Source81/guest前后全文相等、67 bound producer inputs与原21事件/9成功Ready/post-nine均通过，停止盘完整双读核SHA。报告1024210 bytes/SHA `680bf0e2c8099241f7b7ce72e75c0704c51eb19737bd660f5d1ca03aaf47dfd5`，Root保留v161及v160工具失败共7个原文件，retention receipt `9b2dc78475d70a14ede979a1c970f85d02e07c0f13723f29c2dc0b8b4ae839d2`。它只验本轮严格首次，不代签restart或ordinary app。

Root archive-v1实际RC1（12b4c4/session87788→5102a4）是另一处E工具错误：额外要求当前源与冻结拷贝mode相等。`run-startup.py` 当前R为0755，Host-v2/Source81的正文拷贝为0644，10501 bytes/SHA `37db356e8fa99ab551bfce4ea5092f0bc723f4fbcc9e5a15bc9d81a17a19ea82`完全相同；原producer source inventory只有bytes/SHA，没有这条模式等式。原失败脚本冻结，新archive-v2沿原正文身份核对，每个物理输入自己的mode仍完整归档及前后重核，全部proof/strict/CRC/tar门保持。

此前已提交graph的旧Native/strict失败、公开MM诊断以及旧b14图边界独立v157复审继续作为历史保留，不能替代本轮owner验收，也不追加其内部ACK因果结论。

## 归档与磁盘

实际Root archive-v2（0a931c/session69882→1cd771 RC0）生成7个≤40MiB分片，合计258226180 bytes、拼接SHA `848c890e617fc8afdf0b49d4723dc5a5ed1af0d39b42962120985092d22b49fe`。完整gzip CRC/EOF、tar确切member集、每个payload bytes/SHA/mode及全零尾区核对通过，临时完整tar删除。1291个新members、4972个logical payloads、3606个prior archive references；原已提交graph的13parts和其9个predecessor archives均重新完整验证，旧数据按完全相同的bytes/SHA/mode引用。

[归档manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-assembler-owner-manifest.json)为5226757 bytes/SHA `8ac893dacdb79ed0aff868bb74b6599b115ebe23f2eddf3ca7e55c61bad9b611`；7个分片及manifest已逐字/mode/SHA核对后入R。实际保留receipt为6259 bytes/SHA `5be89f858bf08b0734eaff415098e55745aca45341d45f1d11c10e2638b77559`。内容包括本轮完整三份source snapshots、Host两代实际bins/deps/metadata及原失败、Native52/原静态门、严格首次停止事实、owner codec与输入inventory/adoption、v157历史图边界及v158/v159/v161各自scope的独立审查和工具失败记录。原磁盘payload与private keys不入tar。

实际编译产物、deps和target metadata完整保留并核字节/mode/SHA后，仅清理三个本轮自有target：Host-v1 1163035306 bytes、Host-v2 1232316394 bytes、Native52 1640906760 bytes，共4036258460 bytes。旧失败证据、firmware、原producer、停止后的guest盘及外部审查target保持。原停止盘100663296 bytes/SHA `3c878344667399f97ee81166cae3a507d99adc3a72f9b28fe1bc1077c8ee69a9` 留在E，归档只含其完整事实；本轮未运行同盘重启。

本有限项不能关闭完整participant coverage、Namespace/source Action到同一checked deployment/LoadPlan、不可变Assembly/exact ordinary target、闭包强保留、machine grant/User admission、MM Prepared、ordinary SYSTEM/User Start、NORMAL activation、login/shell或完整F1/F2/M1。
