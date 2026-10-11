# 2.1y.1 普通 creator custody 与 resident lineage

## 本片交付

完整2.1y保持开放。本片先在原 AS arena 留住 sealed-unbound 对象的创建来源，
为后续取消接点提供可重验的 custody；没有实际 ordinary MM/IPC/source producer。

原 `Building` 和 `InitialLayoutSealed` 保存 exact MemoryControl/control epoch、MM
Process/lifecycle epoch、assembler Process/lifecycle epoch、LA generation/revocation
epoch、LaunchOperation 和目标 SYSTEM context。move-only lease 由原 Active MM owner
重验 current StartFact，再核原 assembler table 中实际 child scope、issuer revocation、
workspace/deadline 和父额度后产生。同一 LA/launch 不重复分配 AS。没有新 registry、
目标 Process 或 ExitOperation。

seal 要求普通 ServicePager 的 pager 是同一 MM incarnation，禁止 Boot import window，
全部 mapping charge 与原 target 相同。Boot capacity/rollback 和 generic Building abort
不接纳该 creator 对象；attachment release 不能代签 backing/scrub/resource closure。

原 StartPrepare 共用一个 core。内部 creator 入口从真实 assembler 的原 handle table
消费 AS 并安装 Process/permit；无 creator 的 AS 和 legacy external table 旁路明确拒绝。
成功 Move 把槽改为原 DraftBound，原 creator custody 随之消失；拒绝保留原表与 custody。

resident teardown key 使用封闭的 Lifecycle/OrdinaryCreator owner variant。published 与
BootRoot 的原摘要编码保持；creator marker 只存从完整 AS identity 铸造的摘要与 seal。
它本身不授权取消。后续 outer adapter 必须在同一本地 mutation gate 重验 held lease/AS
custody，再预留并提交，覆盖成功 Move 后旧 Copy key 仍被持有的反例。

## 同源验证

Host-v5 与 Native76-v2 使用相同654项原 producer source map，按sorted compact JSON
（`sort_keys=True, separators=(',', ':')`）编码的canonical SHA-256：
`e79f798fc0f1ace19585fdfcfaaad094f63c731c8fb058411536935036b544aa`。
固定 nightly-2026-07-20、offline/locked、jobs=2、incremental=0；Host 原32 MiB栈不变。
本片只跑受影响 kernel lib 的 default/formal 两配置，未声明完整 workspace Host 门。

| 门 | 实际结果 | 原收据 |
| --- | --- | --- |
| Host-v5 | default 1123/0/4；formal 1288/0/4；两实际 binaries RC0，inputs_stable=true | `target/evidence/ordinary-creator-custody-host-v5/receipt.json`，169050 bytes / `020d11252f015638808230f05b327d4d1cfb72255a6382bdd48205f50f0dd19c` |
| Native76-v2 | 原20 calls/17 executable bindings、Native13原 Stack/SP 门；RC0，197.981964750秒，source_stable=true | `target/evidence/native76-ordinary-creator-custody-producer-v2/receipt.json`，2312 / `e864519c2c49a6e050324e8ac530ab14a273bdb9e9d0e0b04d69a2a12a5e1ba5` |
| 原 kernel/HS 静态门 | 两侧各53 positive roots，restore frame16负控各RC1；HS13测试，含56次CSR/frame变异拒绝；bootstrap SYSTEM64944、NORMAL65088均≤原65536 | `target/evidence/native76-ordinary-creator-custody-static-v1/receipt.json`，12956 / `8e027b77fc62af7169fa39a39791470b44b32e13aad8cc9ed51cd13f14d8c383` |
| 当前 compiler type blocks | 63 selected完整blocks（原55加8个受影响类型）稳定；actual delivered RV64 compiler diagnostic | `target/evidence/native76-ordinary-creator-layout-v2/receipt.json`，36170 / `1b6b3902819bd0c4b0fc2066bdf4796eb4ed452e499952d06e893879f31cc443` |

AS slot总大小仍5440 bytes，最大variant仍原TerminalRollback；creator identity及其Option
各144，resident key80、owner72。FormalRuntimeStorage当前29200384，较Native75增加
143360 bytes；原实际 admission与栈门通过，未改任何预算。compiler blocks保留完整原件
及line/offset/length/hash metadata；没有新增DWARF offsets、variant tag或Guest reader结论。

六个新增测试使用原World的真实BootRoot MM、实际 assembler、原 typed child producer，
child generic grant/revocation保持原canonical零值。实际resident/backing/PTE/views fixture
验duplicate、错owner/issuer closing、错launch/MM generation/Boot目标、外部table与无creator
旁路、错charge的effect前拒绝。ABI拒绝保持原AS/LA/table；成功原table Move后lease/key
重验拒绝。MM Active→Revoking后禁止新创建，原World.freeze进一步令实际MM进入ExitPending，
Live StartFact拒绝而held custody/key仍相同；resident page-set预留/validate/abort和effect-free
detach观察通过。测试未提交PTE/fault detach或scrub/resource/root回收。

独立v241核全部654当前source、两实际binary/log全hash和六新增case，接受有限Host内部
逻辑；原报告 `target/evidence/root-f1-boot-issuer-joint-review-v241/ordinary-creator-candidate-v5-none-and-mm-death-review-v2.json`，
226330 / `7f4a713155a49240822683dfc0b5286395034e2f85046871d9df0eff3894ac52`。

独立v242逐项全读20实际calls、17保全Cargo binaries/39 bindings、654当前source、原
Native13 inputs/outputs/函数和minimum-SP预算、两侧53及HS13记录、63完整diagnostic块，
接受有限2.1y.1 implementation/native。原报告
`target/evidence/root-f1-boot-issuer-joint-review-v242/ordinary-creator-native76-finite-mechanism-review-v3.json`，
372985 / `2b824ebe05288861fbbf410164e77dc4feea95a49b300c52c3f9e81a0abbab10`。

## 不可变失败历史与磁盘

Host-v1因offline git cache未接入RC101；v2编译被新测试的可变借用E0503拒绝；v3两实际
binary编译成功，但新World fixture在原32 MiB栈上溢出（RC-6）。随后将fixture按Box返回，
resident marker缩为两摘要，完整identity仍留在原AS中；v4两配置通过，v5再加入None入口、
实际MM退出和错charge反例。原失败runner、日志与receipt保全且不重跑。

| 原 Host receipt | bytes / SHA-256 |
| --- | --- |
| v1 | 108598 / `0187379a80ee1cfb18c2ddb6173a0dd4ba18c8d78b35b208a7ca816130aee05e` |
| v2 | 108600 / `c5be94e870787935b0893d8117d54842c09565bd013aec4209c9916690c66b4d` |
| v3 | 169050 / `659b202c9370e802a2faa0ac57870c564b3e6636c0adfc8a8d4cf29ab5c5664b` |
| v4 | 169050 / `dec99012621d8652f25cb5770f7d34626c09d237263d05d0bc9ab69bee006d67` |

Native76-v1在实际rustc -vV前因诊断wrapper无执行权限RC1，未编译产品；新v2使用独立
artifact/cache路径与0755 wrapper。原v1 receipt1004 /
`9679eac79915a2402e6455a56858a9c47005953a40a2159a32e51e6b3533a792`。
layout-v1的全局type拼写唯一断言遇到不同monomorphization的同名closure；新v2只对63个
selected type逐项严格核唯一完整block，原诊断不改。失败记录516 /
`a4ae7c89287827e77a0a841abacfb8ee62f30f9f05a52c228921438088f46a38`。

已结束的Host-v2至v5和preliminary owned cache清理前，全部recorded artifacts与所有非
object/fingerprint/incremental文件，包括exe/rlib/rmeta/archive/.d，逐文件hash并保留到原
evidence目录的 `retained-compiler-outputs`；preliminary输出留在cleanup目录。771 files /
1009328789 bytes保全，只删1631 compilation residual files /1304468508 bytes。
原路径到保留路径见 `target/evidence/ordinary-creator-host-cache-cleanup-v1/request.json`，
1092903 / `328b16ff5789204e82e08ad051b0e36de8589f7839f2e0c5aed671e5d6a844cf`；
清理receipt1050 / `0fa86220222112aab83e89d0ca2dacbd4241831650dce01673c1ef8bb22aa329`。
共享registry、foreign docs/build、日志、源码、私钥和原receipt未改。

独立v242逐个全读771保留文件，核558个原recorded compiler artifacts均在映射中，
接受Host保全；报告 `target/evidence/root-f1-boot-issuer-joint-review-v242/ordinary-creator-host-cache-retention-review.json`，
655004 / `bf0b9da00561c0047cedb76c413754e9e55f3db802b744d60425172a793dcc06`。

Native76-v2原cache随后清理，1019个current compiler-named outputs与.d保留到
`target/evidence/native76-ordinary-creator-custody-producer-v2/retained-cache`，共1580071390
bytes；被移除cache的原逻辑大小1651180191 bytes，不能把它声明为净释放量。实际artifact
tree、原每call交付binary、logs、proof及diagnostic前后全hash稳定。cleanup receipt513677 /
`a30a3e5fe5182101165ca3055bd819a93615b6423bc3862a8129bd8fedb31c07`；原路径映射
request670828 / `026480fb536a12170506d9c0a9eefa4f7f3a63027148a5d75fec7cb2f9ab5634`，
均在 `target/evidence/ordinary-creator-native76-cache-cleanup-v1`。

55 metadata成员/4315334 bytes已归档到
`/Users/lordcasser/workspace/scriptos-evidence/ordinary-creator-custody-20261011-v1/initial-metadata`。
metadata.tar.gz为804745 / `dde9b816ef913c4be2b34acce4e7ae37f1455636ddbb23556ba07ce6f615d93f`；
manifest41386 / `17d6140c0d05b36288fc3f228d3f32cceaed9e24ec97fbe44c91b1883d20f223`。
源码、helper、诊断、compiler/log/binary bodies和完整reviewer报告只保留原local/retained
reference，未镜像到外部metadata archive。原archive receipt在
`target/evidence/ordinary-creator-custody-metadata-archive-v1/receipt.json`，680 /
`4df4445caafa8872425cb6436093224a662299c8e407bd8a54717a45ccd5d284`，original_inputs_stable=true。

## 下一接点

2.1y.2继续原AS/fault/resident joint gate：Unpublished原lease、Staged原token或Vacant
零残留事实，完整mapping/PTE/page-set/remaining owner与source/backing lease预检，detach
后解除共享预约，真实private last-reference bounded scrub，最后empty root/ASID及单次结算。
必须覆盖旧key afterMove、death、unknown/query、重复终态与槽复用。2.1y.3接实际MM caller /
current MemoryControl / assembler sealed IPC及原operation资源账。普通MM Prepared、Start、
VU、typed Ready/exit和完整F1/F2/E2/M1均保持开放。本片无VM或ordinary Guest验收。
