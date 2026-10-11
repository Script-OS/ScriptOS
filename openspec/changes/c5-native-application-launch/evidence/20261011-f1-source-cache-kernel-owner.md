# F1 ordinary source cache：kernel 物理占位

这是原 `2.1y.3a` 的私有机械前置，接续 `.3a.1` 的 HS v6 backend。
本片把 cache backing 放进原 resident arena，尚不产生 Package source、typed source
handle、content approval、AS mapping、borrow、资源退款或普通 Guest 验收。
`.3a`、普通 MM Begin/Query/Cancel、F1/F2/E2/M1 继续开放。Native major 仍为15。

## 原 owner 内的变化

- 原 `BootResidentGatewayAdapter` 消费 digest-verified CacheResident exact-page reply，
  保留完整 operation、页号、GPA、lease epoch 和 HS Committed/Sealed 状态。
  单页 receipt 还保留原 resident slot/generation；不能凭旧回执绑定复用后的槽。
- 原 `ResidentPageAuthority` 增加 CacheReserved → CacheBacked → CacheClosed 三个私有
  lane，复用同一有界 slots。整对象在首个 HS 请求前一次占位；unknown 不退占位。
  未完成 content/source publication 的页不能进入普通 install/recycle。
- Seal/Release/Abort/ACK receipt 从原 arena 的页集合派生 reservation digest，绑定
  完整请求和每个 slot/generation/page。不另存 operation ledger 或分配新 counter。
  Seal 的本地全部页检查先于状态发布；Sealed replay 不降态、不换 backing/lease。
- exact HS Release/Abort 后保留 CacheClosed，直到原 HS ACK 才退代、交回本地容量。
  迟到页、Seal 和 Release receipt 在 Closed 及槽复用后均不能重新打开原 custody。
  本地 backed-page 计数不是 resident/Preserve 退款；实际 HS 费用仍归原 journal。
- 同一 GPA 检查统一覆盖 cache、anonymous、boot、Detached、BulkRevoked 和尚无可核
  GPA 的 TransportDetached。消费真实 HS Release/Abort 后退出物理唯一性检查；
  CacheClosed 不再持 backing，但保留 local slot/generation 到 ACK。
- 原 boot facade 核 Active MMReady/current generation 后借用同一个 private mailbox。
  它仍不是实际 current-MM capability 与 sealed assembler request 的 Native gate。

执行期间不得复用全局 operation id。下一实际 MM source operation 必须消费原 namespace
和 highwater，保留 terminal/tombstone、未交付 reply/transfer 和 source custody。
测试中 ACK 后用同一完整请求重新占位，专门验证旧 local generation receipt 的拒绝；
不表示生产 MM/HS 允许这个 id 重新 Prepare。

## Host 与失败历史

所有 runner/receipt 只执行一次，不修改旧版本。产品源为656份；当前通过候选由
`ordinary-source-cache-kernel-owner-host-v3` 绑定。

| runner | 实际结果 |
| --- | --- |
| host-v1 | default 1133 passed / 0 failed / 4 ignored；formal 编译 RC101，wrong-owner fixture 函数被局部变量遮蔽 |
| host-v2 | default 1133/0/4；formal 1306/1/4，旧 DriftRange fixture 修改了 Cache 的 MBZ base_page，canonical fixture 断言先失败 |
| host-v3 | default 1133/0/4；formal 1307/0/4，整体 RC0，source/tool/config pre/post stable |

v3 有6个 cache owner 和3个 gateway 新测试。覆盖全对象容量/原占位重放、exact
request/page/GPA/lease、Sealed 降态、物理别名、全部页 Seal 预检、unknown/wrong
owner、Release/Abort/ACK、同请求 Closed 拒绝，以及预先取得的旧 Materialize/Seal/
Release receipt 跨 ACK/slot generation 复用后的拒绝与新 backing 不变。

原 receipts 位于 `target/evidence/ordinary-source-cache-kernel-owner-host-v*/receipt.json`：

- v1：140649 bytes / `3ab563de2fed6dc133270510287fee35abebf21353f6a311442a91c17e10da2e`。
- v2：171336 / `ebc1a78bcc9a0aaa919185b799daeb90f78a153b56436c43d38d7098a8887090`。
- v3：171333 / `3dd7b0138248d47b408fa6e60ee8e50f466c903f128351198b11d0f6b2e0c239`。

独立 v252 接纳这6个 kernel 文件和当前 Host 有限机械范围，未代签 Native/source/Guest；
报告 `target/evidence/root-f1-boot-issuer-joint-review-v252/ordinary-source-cache-kernel-owner-host-review.json`
为300192 / `8db5cc2216dbc6c17317b69440878d4e3c2fa2747f51635fdf5512b08977685c`，
result为 `PASS_FINITE_KERNEL_CACHE_MECHANISM_HOST_REVIEW`。

## Native 与原预算

Native79 在首个 rustc 执行前因新诊断 wrapper 无执行权限失败；产品输入稳定、无
compiler artifact。原失败 runner、日志和产物目录保留；receipt 1008 /
`5864b135439d06e004cb30f4a90e048ad68b18065ef8940270a672d865a203e0`。

Native80 使用新 runner/wrapper，仍调用原20-call producer和原预算：实际 RC0 /
185.984880959秒，656源与 Host-v3 相同，source/tool/config pre/post stable。17个实际
compiler artifacts 为1个 host Mach-O 和16个 RV64 ELF；其中13个 Native、两侧 kernel
和 HS 沿原链生产。原13 Native 全 RootImage/SP 栈证明通过；两侧53个 kernel roots、
bootstrap/zero-frame Restore与frame16拒绝门通过。SYSTEM bootstrap65200、NORMAL65344
均≤65536；trap最大236784≤507904；HS123568≤131072，原13项HS对抗测试通过。

原 producer receipt `target/evidence/native80-source-cache-kernel-owner-producer-v1/receipt.json`
为2315 / `6fff31bab7a870541292c49674a8483faa30d96ca83de20a04f9ddb4eb47fe18`。
static-v1 receipt 为12942 / `84e094bbf22064f03bf4e984a341adaa24640bfade42b5ccb1dc828a9fc3440a`；
实际 `/tmp/scriptos-native80-artifacts-20261011/native-stack-proof/receipt.json` 为164486 /
`93aefe66c47439d8845d8c90ab5aa8ed427825267c2d48d11dfc389dca6871e0`。

同一个实际 kernel compiler 只追加 `-Zprint-type-sizes` 诊断，原 code flags不变；
`target-layout-calls/24943/type-sizes.txt` 为2176181 /
`fe68da988367e5b5b4b8731932c750f4180052d1325b59bba671b7cb3bf8eea2`。
原66个选定完整 layout blocks 的 size/alignment 均未变；只有
`fault::ResidentPageSlot<16>` 的完整 block 增加三个 cache variants。
原 resident authority 5820448 bytes，runtime aggregate11677696 bytes，均保持。
layout-v1 reader 因非选定 pretty typename 重复而退出，原 reader/request保留；
fresh layout-v2只要求66个选定 block唯一，receipt29192 /
`83d3c891165402305e089a3b61ae3f017d26946e260b45f424d2f4ab8f7d2929`。
这些是实际 compiler布局与原预算门，不是字段 offset、variant tag、cache Native请求
或 source Guest 的证明。

## 清理与下一真实接点

Host cleanup-v1 保留3个实际测试 exe 后删除 v1/v2 自有 cache 1100086944 logical bytes；
receipt 3482 / `681d7f94df5e18c67e2bf1057179270fa6955c2b7198791270a2a9474d991aec`。
cleanup-v2 保留 v3 两个 exe 后删除自有 cache 667251968 logical bytes；receipt 2191 /
`b1d447cf64c5efa0a831f8de63d0a3bfc21ea4d79984d65dc865da64e0460bac`。
原日志、receipt 与工具配置保留；未删除 shared registry 或其他 agent 的文件。

Native cleanup-v1 实际清除 Native79失败与Native80完成后的自有 Cargo targets；
删除1651714272 logical bytes，当前 compiler命名输出与`.d`共1019成员/1580521243
logical bytes 在 producer目录以 hardlink保留，故不把删除量全算作释放空间。
原 delivered artifacts、诊断、日志及 proof稳定，Native79/80分别3/137个 payload只stat，不读/哈希
SOURCE/raw/private。receipt515776 /
`89dacaed9e20cb87d8cd7f919ea4bd5d17f357d3a90355328b08e0f5f6a7f9b1`。
这些 compiler ELF/rlib 是原本地 reference evidence，本片没有 metadata archive。

下一片继续原 Package producer / assembler LaunchOperation / MM operation / kernel source
owner。实际 Package keeper 与 AS borrow 必须各保存真实 generation/custody；最后一个
Process attachment 撤除但 keeper live 时返回真实 ReleasedBorrow，保持 cache bytes、lease
和 resident charge。当前 CacheBacked 没有 AS attachment，不能拿本片内部测试代签该场景。
实际 ObjectAccess、typed Close、IPC result/transfer/undelivered cleanup、current MM/原 Reply
认证与真实 Guest 仍分别验收。
