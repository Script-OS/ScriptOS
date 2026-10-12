# 2026-10-12：Source sealed content READ 有限候选

## 范围

本片是 task 2.1y.3a 内已登记的实际字节前置。当前持有者经原 typed Source
op2 读取 exact Sealed cache；原 HS WorkspaceMemoryJournal/FrameLedger 验证原 lease，
通过原私有 scratch 返回整页及独立 READ digest。VS 验完整 echo、lease、correlation、
状态和整页 digest 后，只同步 copyout 当前 AS 内对象范围的 1..480 字节。

Native ABI major 17、private gateway v8 action10 是 exact 新合同；原字段存储复用为
payload_bytes/payload_digest。Source refs、keeper、cache/virtual custody、费用和原
owner/ledger 不变。实际 assembler 在同次 Source Observation 完整绑定比较后读取
全对象，按原 domain/长度/hash 校验，成功后才 retain。未交付 actual MM 独立
full-input checker、ordinary Begin/Query/Cancel、AS mapping/borrow lifetime、死亡、
physical/business ACK 或完整 3a/M1。

登记前真值在 `target/evidence/source-content-read-registration-v1/{before,receipt}.json`；
v310 C1 的匿名 op7 排除 Read10 补登记在
`target/evidence/source-content-read-anonymous-registration-v1/{before,receipt}.json`。
C1 复用同一有限项：Shared typed validate/to_words 和 raw decode 均拒绝 Read10，
kernel 原 private-only 拒绝臂完整匹配；合法公开动作和 private Read 正常往返保持。

## ABI17 原 producer 与独立前像

当前签名 fixture 使用原 producer 的 fresh v3，81 个既有输出从原产物安装；SDK
build/link/export fresh v3 的四个公共 digest 与 catalog 也由原 exporter 生成。
详见 `crates/packaging/tests/fixtures/native-provenance/rebuild-20261012-abi17.md`。
没有改写签名、Source body 或二进制字段来通过门。

原 Shared InterfaceContract/PackageManifest 独立 Python fixture producer 的 ABI literal
更新为 17，完整重新生成 wire；typed validator 拒绝 16。BootPolicy synthetic topology
完整显式前像首先复现 ABI16 旧 golden，再与 ABI17 公共 SDK 一致；最终 receipt 为
`target/evidence/native-abi17-topology-digest-v3/receipt.json`，3714B，SHA256
`39e0f71e5bc08529b0fb226037ada2176e5a84a9f856123177c8565517885483`。
两次 reader 准备失败保留原件，不从失败测试的左值生成 golden。

两处 Host fixture requested-byte 门保留原辅助额度 2527B。固定父提交
`ab35b0e5ab176b44b749e5b5b7341336aa3715d6` 的完整旧测试、完整 diff、公开旧 ELF
均保留于 `target/evidence/native-abi17-heap-fixture-accounting-history-v2/`。
旧 ELF=20728B，当前原 ELF=21560B；
`244937 - 221682 - 20728 = 2527`、`245059 - 221804 - 20728 = 2527`。
新增 832B 仅对应 ELF 长度增长。原 allocation/allocated/committed/leak exact 断言
及生产 reservation 路径不变，不据新观测 peak 反推额度，不代签实际 Guest 预算。

原 sort proof protected closure 全文重审仅更新 sealed_object 的已登记固定非递归
READ 验证和 package_manifest 的 cfg(test) ABI literal pin。原全 closure、输入界、
递归公式、unknown-call 集合及预算不变；v1/v2 receipts 保留于
`target/evidence/source-content-read-sort-proof-reaudit-v{1,2}/`。

## Host

失败逐轮保留。Host v1 在准备脚本语法检查前失败，未运行编译或测试。
v2 真正执行后暴露旧 wire golden、旧 ABI16 synthetic topology、fixture 长度门和
kernel private-only match 不完整。v3 的九产品库通过，但新 runner 错误地对
hivebase 整 crate 执行 aarch64 Host test，SBI RV64 register 无法编译；产品 SBI
配置没有为此修改。v4 改用原 isolated HS harness，发现 READ 的 mutable scratch
到 immutable 定长引用转换 E0277；修正仅为 `(&*scratch).try_into()`。

fresh Host v5 同 670 scoped inputs 全部稳定，无过滤：

| 原 gate | passed / failed / ignored |
| --- | --- |
| Shared default / c4 | 474/0/0，482/0/0 |
| Runtime Native | 66/0/0 |
| Package Native core | 11/0/0 |
| Packaging | 195/0/22 |
| Services default / c4 | 316/0/0，414/0/0 |
| Kernel default / formal | 1140/0/4，1351/0/5 |
| 原 HS journal harness | 69/0/0 |
| 总计 | 4518/0/31 |

`target/evidence/source-content-read-host-v5/receipt.json`：341915B，SHA256
`61a8b4bd63285661461c2166c8babf84c23896c73d3172424b6ff7616d7a0df5`。
覆盖 typed shape/SDK、全部原 Source authorization/对象边界、匿名三入口拒绝、
private request/reply/full-page digest 与 drift、VS scratch/workpage 擦除、原 journal
READ 状态/owner/lease 拒绝，以及 assembler 全对象分块/hash/失败路径。

原 isolated HS harness 只导入真实 frame_ledger/workspace_memory 模块，journal 测试
使用原测试 data plane；未导入 boot_private_handoff.rs，不声称 Host physical RAM
回读接纳。v4/v5 request 中 aligned RAM 描述不准确，原件保留，另附
`scope-correction.json`；v5 为 926B，SHA256
`9849c378a82ce3815e4e9a7ed79db5add622d3520ec85220323cba644e092f88`。

fresh Native103 原 Source/parser/Manifest 与九 SYSTEM root current caller 的额外完整
Host 验证见 `target/evidence/source-content-read-canonical-caller-host-v1/`。
原 opaque Source 只交原 parser，root 未读取其 body。三组完整库测试为
1140/0/4、1357/0/5、414/0/0，总计2911/0/9，248.440694s、RC0、无过滤、
全部产物/source pins 保持稳定。receipt 为202053B，SHA256
`0c94167989375eeaa410066b39ff31157487cf578fa24e859198f24e6ee9e25d`。

## Native 与完整布局

Native103 首次原 producer RC0，198.976751s、源稳定，20 calls / 17 实际 compiler
产物、原 13 Native Stack/SP gates 全部通过。原两侧 kernel 53 gates、zero-frame
restore-prefix 对抗例、HS 原 stack 和 13 adversarial gates 也通过。
static receipt `target/evidence/native103-source-content-read-static-v1/receipt.json`：
12823B，SHA256 `f2c549503327d7f97babaeebf369a081459664248bd4056f439eb7aa2619a30a`。

全真实 compiler report 7146→7150 blocks；7144 原块完全一致，仅归一化源坐标。
两处完整 named replacement 为原 256B WorkspaceMemoryPage 两个字段改名和原 1B
WorkspaceMemoryAction 新增 0B Read variant，旧尺寸、字段次序和 padding 保持。
四个新增 local closure/borrow Result 布局逐字记录，没有持久 owner。
`target/evidence/native103-source-content-read-layout-classification-v1/receipt.json`：
6384B，SHA256 `5575e4ca7475e923bd7ee6b310a10cdf7989929a86d22fef2fcd3840b0d67664`。
这些布局差异不丢弃；实际新路径栈同时受原预算检查。

## 实际 Guest：首个 Source PASS

fresh harness `target/evidence/native103-source-content-read-guest-harness-v1/` 复用
原 Ready/acquisition 两个 strict reducers 和原 Observation reducer，不修改成功规则。
新增 public op2 request/reply scalars 与严格 content reducer，要求同 receiver-local
Source/assembler frame，Observation 后从 offset0 连续 page-local 分块，原有限
launch deadline、exact complete success，在实际 assembler full-object hash/retain
后观察下一次 AcquireSource Start 或循环完成后的 idle Clock。

原 42 synthetic negative cases 加 27 READ negatives 通过，只是 observer 验证，
不代签 Guest。failure-only Source auth PC/RA 的 220 点均由当前真实 ELF 的完整
st_size 寻址。观察仅 public NativeTrapFrame 标量；不读输出缓冲、Source body 或
private state。public events 本身不独立暴露 expected 全长度/hash，联合冻结 actual
assembler 同次 expected/source 变量和全对象 hash-before-retain 路径证明其接续。

实际 Guest 原件位于 `/private/tmp/scriptos-native103-source-content-read-guest-v1-20261012/`。
原设备、512MiB RAM、单 hart、Native finite deadline、1800 秒 outer budget 均保持，
首次运行 PASS/outer RC0，785.149870s，输入稳定，无超时或重启。observer到达finish后
harness终止QEMU（signal15）并完成GDB清理，不声称Guest自主关机或长期运行。
156 个严格事件含九个 canonical Ready、首 Source 的14次Building及一次Sealed、
Acquire/TakeResult/Close、200B Observation，以及同 Source/frame/deadline 的48次
连续 READ 成功，共21560B，随后观察实际 assembler 的下一次 Source acquisition。

Root exact acceptance 同时核原 Ready/acquisition/Observation reducer 完整函数不变、
全部69 synthetic negatives、同670源与Host/Native输入、完整事件顺序及全部现有
22份外来文件不变。READ总长度与当前公开consumer ELF长度一致；全对象hash依赖
冻结实际assembler的同次expected/source与hash-before-retain路径联合证明，公开事件
不独立证明内容或所有Sources。receipt
`target/evidence/source-content-read-guest-acceptance-v1/receipt.json`：2829B，SHA256
`8d9c2fbb73536369e1953544fe9eeb3e6152af2c862d09ec4740f0eaf8325558`。
父3a、其他Source、ordinary MM、AS/lifetime/fees与M1仍开放。

## 完整 HS aperture Host 与独立夹具债务

沿保留的20261006原root-host-harness重新导入当前原boot_private_handoff、reservation、
FrameLedger、frames、platform、boot store/block及workspace_memory模块。原G-stage
映射、实际aligned RAM和lease/owner不替换；原hart/HS Bare/console/scripted device
只提供Host硬件边界。原Native kernel receipt以不可构造空enum满足当前投影签名，
不能产生授权；未执行kernel entry、terminal receipt或设备退役。只移除历史harness
自己添加的两组M1硬件integration测试，没有删除或过滤任何产品模块测试。

v1/v2因旧lock引用未缓存依赖失败；v3/v4因原Host硬件adapter旧签名失败，均保留
完整输入与日志。fresh v5实际default/c4编译成功并无过滤执行所有模块测试，输入
稳定。两组原实际RAM测试
`runtime_materialization_zeros_whole_extent_once_and_revalidates_original_mapping`均PASS：
原RO/RX两种Sealed映射的两页重复整页READ、zero tail、独立digest、原lease/usage/PTE
不变，原真实leaf漂移的release预检拒绝及恢复后scrub/release均通过。READ自身的
drift-before-copy和失败scratch清零由原journal测试分别覆盖；不声称真实RAM测试
单独注入了READ的leaf漂移。

完整结果为default136/1/0、c4 140/12/0，整组RC101。失败集中于原
`boot_store/m1/tests.rs:117`的synthetic workspace构造（default1/c4 10个测试），及
原local_workspace_binding_tests两个旧Package advertisement夹具。后二者仍填mask3，
当前原validator要求31。这四个完整相关文件和boot_policy生产前缀与固定父提交
逐字相同；本片没有修改它们。夹具债务独立记录并另行修复，不把失败改记为PASS。
完整旧夹具/validator和生产前缀比较保留于
`target/evidence/source-content-read-hs-host-failure-classification-v1/receipt.json`：
6984B，SHA256 `6f2e6d5f37c9f4fa0d9f7731584417f280e059edb89a5598f946ff7bf5860420`。
该次比较没有执行baseline测试，随后单独补实际固定父baseline，不覆盖原回执。
v5 receipt `target/evidence/source-content-read-hs-aperture-host-v5/receipt.json`：
149698B，SHA256 `30ce1f67fa1d9916799c5cf471952d001ad0afb770a31e0cba4db55d0c776d95`。
review v315已独立接纳上述有限actualRAM正向门；完整HS全测试及父3a/M1未由该门代签。

fresh固定父Host运行把ab35b0e5的156个完整public git blobs导入同一硬件adapter，
只生成独立依赖workspace manifest。default/c4均实际编译并无过滤执行，源与所有
frozen输入稳定，结果135/1/0、139/12/0，RC101。与当前v5逐项比较，13个失败的
完整集合及顺序完全相同；当前唯一新增PASS为原journal READ边界回归。两版本的
原真实RAM测试均通过。由此证明这些全量失败在本READ产品改动之前已存在；不把
整组失败改记为PASS，不在本有限项改这些夹具。
`target/evidence/source-content-read-hs-aperture-parent-host-v1/receipt.json`：149782B，
SHA256 `d6676abb11bcb75c6631234d043c75be0602226085afa3a580727352fbb70bea`；
完整执行产物/日志及失败集合比较见
`target/evidence/source-content-read-hs-aperture-baseline-comparison-v1/receipt.json`：
66511B，SHA256 `72282ea68a97cf1fc12d0a479d846670027cb5d751aff9c2cc4840f61d209249`。

### 原真实 RAM 的 READ 失败路径补例

review v315要求直接验证实际READ遇到leaf漂移的行为。补例登记前保存完整原模块，
只修改同一cfg(test)测试体；生产前缀117974B，SHA256
`64f128cb6fd8492900f87dcd2b2ab944c773973345061d12fe0d74acb24f4db9`逐字不变。
同一实际RO/RX原RAM/lease/PTE先成功，再注入PTE_W并调用READ：返回Failed、
payload长度和digest为零、整个scratch清零，原operation/usage、ledger全部11字段、
exact lease、漂移PTE及完整2MiB RAM hash不变；恢复原权限后同一READ再次成功，
随后原release/scrub/ACK继续完成。

v6新增断言直接比较不带Eq/Debug的LedgerStats而编译失败，原件保留。断言改为
11字段tuple，不修改生产trait。fresh v7全部模块无过滤执行，default136/1/0、
c4 140/12/0、RC101、输入稳定；上述原真实RAM测试两组均PASS，失败集合与v5及
实际父baseline完全相同。v7 receipt为149698B，SHA256
`7d90afbe96d36dbb240449bddc31f068146303a05f211b5874a5802521608484`。

追加测试后的完整670语义输入与Native103、Host v5、canonical caller Host v1分别
比较，唯一差异为上述cfg(test)测试体。保留完整旧模块并核生产前缀不变；原17条
实际compiler命令均为build、未启用test。原Native/Host/Guest回执保持原冻结输入，
不将它们改记为追加测试后的新执行；追加测试由fresh v7验收。
`target/evidence/source-content-read-test-only-equivalence-v1/receipt.json`：97314B，
SHA256 `b76315c722d4a3f22da3dc4ac07e6f0a4b406a96c9542b18661affda5d417293`。

旧HS正向夹具失配登记为tasks 6.1/6.2，另片修复并提交；不放宽issuer/ABI或
advertisement生产validator，也不据本补例关闭完整HS、ordinary MM或M1。

## 独立有限接纳

review v313接纳原Host与完整旧heap额度，v314接纳首实际Source Guest读取/hash接续，
v315接纳真实RAM正向门并指出缺例与两项独立夹具债务。v316完整核原Native103的
20 calls/17 programs、13 Native预算、双kernel各53 gates与HS原静态预算、完整
compiler布局、canonical Host2911/0/9、实际父baseline，以及v7非法leaf READ补例和
生产前缀不变后，允许关闭本有限READ子叶。v316报告为
`target/evidence/root-f1-boot-issuer-joint-review-v316/native-original-budgets-layout-canonical-host-and-read-leaf-acceptance-review.json`，
51952B，SHA256 `49b780c5011c56f38bace9ae6aa2f3a2291396de9e0472bce74fe7b1e90706ba`。
完整HS仍FAILED；两项旧夹具需独立修复。未验收所有Sources、ordinary MM/AS/lifetime、
实际运行峰值、中断/压力、登录/shell/app/deps或完整3a/M1。

## 磁盘清理

用户要求的 `/tmp` 历史 public duplicate 清理 v3/v4/v5 共 110 文件、约150MiB，
每项与 canonical retained full-byte hash 相同，lsof 无占用，迁移对应与删除回执
均保留于 `target/evidence/tmp-cleanup-20261012-v{3,4,5}/`。其他项目、opaque 输入、
当前 Native102/ABI17 inputs 和不可确定的 artifact bundles 保留。

Native103 编译结束且原证明生成后、VM 启动前沿原清理脚本删除其 owned Cargo
中间文件 1533856521B。17 产物及 actual target aliases、SP proof compiler inputs、
全部 .d、日志、receipt、布局保留；Source/raw/keys 仅 stat，不读取 body。
cleanup receipt `target/evidence/native103-cargo-cleanup-v1/receipt.json`：433B，SHA256
`b653bec1ca73b08bafd9c5e482d1d94542961f0a206833eee1dc574c491aa909`。

磁盘空闲随后降至约3.4GiB，再沿原Host cleanup边界清理七轮已结束的root历史
Cargo cache中间文件：完整核所有原compiler artifacts，保留原receipt的实际test
executables、全部depfiles、target ELF/.a，以及cache外所有request/receipt/log/harness。
失败前代也保留原测试程序和日志；其他项目、reviewer目录与opaque输入不触碰。
fresh v2删除7368293356B（约6.86GiB逻辑量），结束时空闲11995045888B，protected
全部稳定。v1在同FD stat比较误含read更新的atime处失败，未生成request或删除；
v2只排除atime，仍完整双读并核device/inode/size/mtime/ctime。
`target/evidence/ended-host-cache-cleanup-20261012-v2/receipt.json`：400B，SHA256
`f9edd385300393c2491136d3706bb977065bc2ca66a7f3fb630c41103bba6d3a`。
