# 当前实施与验收边界（2026-10-11）

## 实施

本地Reserve/view/publication与真实fault捕获/MAC分相位；显式CommitResident沿原journal逐页完成
resident attachment、RW/NX PTE与translation closure。MM沿同一operation在全范围canonical
Committed后计resident一次，Prepare仍预留完整需求；unknown、Abort、重放和authenticated
Fault Installed不重复收费。Decommit按内核exact关闭页数退款一次，并保护boot baseline。

## Host

| 执行 | 结果 | 范围 |
|---|---|---|
| 原kernel Host v2，nightly-2026-07-20，formal-m1 | 1258通过、0失败、4 artifact-dependent ignored；实际Native59补充4通过 | 本地keyless事务、逐页PTE、重放、部分失败、原认证与退出闭包；不证明Guest启动 |
| MM resident账务 v1 | RC101，缺少arrayref本地依赖，未编译 | 环境失败，未重跑该runner |
| 项目内locked依赖补齐后的MM v2 | RC0，64通过、0失败、0 ignored，13.14秒 | MM boot/runtime registry、unknown/Abort/replay、满quota fault不另计费、直接Commit后退款、boot baseline与长期journal/Invocation循环 |
| 仅格式与注释归属修正后的MM v3 | RC0，64通过、0失败、0 ignored，12.55秒 | 相同MM回归；新源码与实际测试二进制单独绑定，未改变运行语义 |
| 原entropy-core Host门 | RC0，24通过、0失败、0 ignored，2.15秒 | 未CryptoReady的安全输出拒绝、source unavailable、health与counter原门；不证明Guest状态转换 |

MM v2命令：

```sh
CARGO_HOME="$PWD/target/evidence/cargo-home-m1-20261010-v1" \
CARGO_TARGET_DIR="$PWD/target/evidence/mm-explicit-resident-host-v2/cargo-cache" \
CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_MIN_STACK=33554432 TMPDIR=/tmp \
cargo +nightly-2026-07-20 test --offline --locked -p scriptos-system-services \
  --lib --features c4-memory-import,m1-boot,package-verification \
  --message-format=json mm_registry -- --test-threads=2
```

MM v2实际Host测试二进制（ARM64 Mach-O）为23700952字节，SHA-256
`56c01f4fcf4937dad04c184fa852f036bf55da2f148d279df28ca5a426b6d96e`；执行收据SHA-256
`4ee6fa1081bb520cffeab180f370a65299593f3463d7f7f5e00872e750d44a30`。
646项源码在执行前后相同；相对已验收Native59只改变MM registry、对应tests和MM调用方三项，
八项kernel实现输入未变。源码清单canonical JSON摘要为
`0fbdd66c92f89d4d5040f5763e9929982d9e307061085dca94649c84afbdebd2`。
此摘要已按原producer、MM Host和Guest的实际清单逐项核对；早期未提交记录中的摘要值有误，
原执行输入及收据未改变。

entropy-core Host门的实际ARM64 Mach-O测试二进制为1443008字节，SHA-256
`4ba61edaaeabd27e7f39e0390b0b725dc47e64c80857e40f8eed2481ea925d9e`；24项原测试均执行，
当前646项源码稳定，RNG首次序号恢复候选尚未应用。

提交前仅调整MM测试三处表达式换行，并将原authenticated reply方法的注释放回该方法。
fresh MM v3的646项源码在执行前后相同；相对Native61只有这两个文件改变，新map摘要为
`af48d3a343214d9b713ee14bb7bade4eb46f3ea8fc2a714fb86dc8774da67439`。
实际23700952字节测试二进制SHA-256为
`bdb6913aa68c5dd86ae6f5f9a2bf155d526dee4ab8924b085256500b0c37e5d1`；收据SHA-256为
`a361c370f238509bd7cc6bf9fe99cb774aa36185cbedfdec0e97fb6c31fdf37d`。
本change的11项Rust文件定向rustfmt检查通过。全workspace及两crate的cargo fmt检查仍报告
范围外既有格式漂移，涉及device_gateway、formal_runtime、lifecycle、system-services/lib等；
未混入本次改动。旧Host/Native/Guest的literal source hash仍按各自原输入保留。

## Native与Guest

Native59原完整签名producer、Native13 Entry/stack、两侧kernel51/bootstrap/restore及HS原门已通过。
正常strict first、补充public正常配置与独立无熵配置均没有达到完整九Ready。补充两轮按原
1800秒预算终态RC124，输入前后稳定，各只有七个canonical Ready和严格frame/PC+4配对。

两轮均观察到同一Package caller/AS、mapping56/epoch1下的32KiB Commit成功，以及该范围内
完整268字节memset返回，原SATP、GP、RA和destination一致；没有据此宣称触达整个32KiB。
正常轮公开MM陷入为scause2/stval0，实际ELF offset0x11376指向原contract-failure入口，并见
原terminal-fatal入口；没有观察到typed MM Err，不能把源码账务缺口代签为实际Guest根因。

无熵轮采用连接保持的QEMU EGD后端，只排空公开两字节请求头：19771次请求、4763648字节
请求量、发送0字节，QEMU结束后peer EOF，后端无错误。旧observer错误使用Endpoint slot4，
实际EntropySourceClient为slot1；零Start/Take计数不能证明未调用。该轮缺少实际nonSuccess
provider回复、对应consumer Take、全窗口Unarmed以及完整启动证据，不能关闭1.5。

正常补充轮收据SHA-256：
`13cb98fee0e4f1e04a11b386595b1dd91cc8a6b401546a729ca7ed9920285d00`。
无熵补充轮收据SHA-256：
`7f7720f9b643b8d2d31e021e26f9ed6b0adfb870bff38d37f83a262cb5448378`。
旧EOF后端忙循环被宿主中止，仅作为harness失败保留，不是OS失败或无熵验收。

MM修复后的Native60因nightly标准库依赖尚未缓存，在首次Native编译前失败；未改预算或源码。
locked补齐标准库依赖后，fresh Native61原完整producer RC0、202.88秒、646项源码稳定，
与MM Host v2相同。其运行期准入、Guest验收和M1仍待后续门；不重跑旧runner。

Native61后续静态门RC0、输入稳定：SYSTEM/NORMAL各51个原调用深度root通过，peak236720字节；
bootstrap64240/65536，restore前缀0字节，修改该前缀SIZE为16的负向用例均拒绝。实际两kernel
fail-stop均为原无link self jump。HS原13项对抗测试通过，Native13 Entry/stack由原producer执行，
没有提高任何预算。静态门收据SHA-256
`0ec89f92b0fba89a9e22e436921358b72122a925ff8f157f559396c9e04893b4`；Native13收据SHA-256
`fbb38ae24404e12a879ccc93bb6b863a5a3d58252aadf32b17fc09cc8366d582`。

Native61无熵补充v1在642.91秒以RC1结束，646项输入稳定，已有八个canonical Ready。
失败来自补充observer的2048条MM诊断上限，非timeout，未见公开同步fault或terminal-fatal。
Host reader v1错误要求所有MemoryControl回复成功，遇到正常WouldBlock后失败；fresh v2沿
实际Shared公开codec验证451项完整120字节descriptor、397项成功observation，并保留54项
WouldBlock，不能把它们解码为成功。联合method/action覆盖Reserve、Preserve及Decommit；
后段原operation142的Decommit Commit为`[0,142,9,524290]`，即Committed和exact退款8页，
随后原Acknowledge在WouldBlock后成功。外层operation7只表示TransactAnonymous；descriptor的
action在bits32、method在bits40，不能以号码7推定Decommit或退款。

该轮后端全部4104344项公开EGD请求头已流式核顺序、合法长度、zeroSent、EOF和原SHA；
请求量988905472字节，没有发送熵字节。巨型逐header日志只保留完整归并、首末样本和原收据。
typed归并收据SHA-256为`7393544126898856448089467c5491ab488c77889b7bf0264666a1d8e58dd7f4`。
本轮没有完整strict finish或source/key全窗口summary，仍不关闭1.5。fresh候选在原Package
成功Ready restore后结束MM-provider捕获；source/key/fault/terminal观察继续到原strict finish，
原九Ready、PC+4、恢复门、2048上限及1800秒预算均不改变。

Native61无熵补充v2沿该有限观察边界执行，原strict门PASS：630.31秒、GDB/外层RC0、
输入稳定，角色1–8及11共九个canonical Ready与PC+4回复，继而原post-nine restore和finish，
合计21项strict事件。1378项诊断中没有公开同步fault、terminal-fatal或诊断错误；最后唯一
全窗口summary确认same-range consumer完整memset返回、45项Committed范围及九Ready。
MM-provider捕获在原Package成功Ready restore后结束；source/key/fault/terminal观察持续至finish。

公开SourceStart成功一次，RNG ReplyCommit及Entropy Take终态均为零，唯一fault-key-install
入口计数为零。构造初态、唯一source Take→ingest→CryptoReady路径及唯一生产arm路径的
源码与实际ELF观察联合证明该窗口没有CryptoReady，fault dispatcher保持Unarmed。
Entropy仍为初始Unseeded；不能称实际DegradedNoEntropy，也没有观察到negative provider回复。
连接保持的后端核验3870373项合法两字节请求头、932532224字节请求量、发送零字节及peer EOF，
首16项和每4096项保留样本，其余仍完整核长度并计数。后端零发送只是熵源不可用的条件证据。
外层收据SHA-256：`7ae18233edc17ee246327097d06f63f5f0f68598523c2429e3783617a3bcbdc3`。
此结果签定该有限keyless本地consumer启动窗口；正常启动、同盘重启和NoChange另需原门。

Native61正常补充v1按原1800秒预算终态RC124，输入稳定，八个canonical Ready，1817项诊断，
没有触及2048上限，也没有公开同步fault或terminal-fatal。最后MM的operation126 Preserve
Commit成功，后续CommitAnonymous的provider ReplyCommit成功，下一次Receive为WouldBlock。
该静态停点不证明caller完成Take/Close。原journal收到同requester更高已认证请求才退休并
Acknowledge旧operation，因此此时缺Ack本身不是错误。根因仍待公开client/idle进展核验。
外层收据SHA-256：`d80fafda657e7d8b9f9c946878739f217967555d08beae1a9aea30b690e71d02`。

正常补充v2的fresh公开observer确认Entropy的BootInstallFaultReplyKey沿actual单ecall返回
原PC+4，KernelStatus为Success；结合唯一生产arm路径，只签定该实际安装成功点。
随后八Ready，1405项诊断，在376.08秒因observer从kernel dispatcher读取Assembler用户指令
地址失败而终结RC1；属于补充harness失败，不是OS拒绝、timeout或2048上限，也不重跑该runner。
原无补充观察的strict-only正常cold门使用独立目录执行，保持九Ready、恢复门和1800秒预算。

该strict-only正常cold门按原预算终态RC124，1800.29秒、输入稳定、GDB终态为null，
17项事件只覆盖角色1–8的八个canonical Ready与PC+4回复，没有角色11、post-nine restore或finish。
十二项原输出和完整绑定输入已读回；外层收据SHA-256
`1e0717c7471490b5ac00cde2b27330987c5a75f644e1171f6ac597d9b69c02c6`。
该失败不提供合法restart parent，正常启动停点由独立补充观察继续定位。

正常补充v3去除kernel dispatch上下文读取用户指令的observer错误后，按原预算1800.28秒
终态RC124，输入稳定，八Ready，1455项诊断未触及上限，无diagnostic_error或公开fault marker。
Entropy原ecall+4确认BootInstallFaultReplyKey成功。最后RawStore公开请求与已接受role6的
同frame、sepc及GP绑定，ProcessExitDeclare声明WrongState/RuntimeState，随后原terminal idle
入口被观察一次；不据此签定D90完成或内部CAS根因。Assembler pending op9只是静态ELF候选，
仍缺RawStore实际Receive绑定。外层收据SHA-256为
`a3d0983a7729777992715353a74ed9dcb76a958c2effb0ff157ca4a493742525`。
本轮完整输入、输出及失败盘由实现者和reviewer独立读回，没有角色11、finish或restart资格。

## 留存

本change只保存简洁结论与可复现命令。新执行收据、诊断与候选在项目`target/evidence/`；
原producer要求checkout外互不包含的目录，故新Native输入及Cargo target位于`/tmp`。
失败轮自有编译树已清理；停止的旧Guest失败镜像不作为restart输入，结论收敛后清理。
不在项目或`/tmp`之外创建目录，不另存完整源码或编译树。

Native61原producer门执行后已清理自有2748项、1646927337字节Cargo缓存；39项后续Guest
producer binding全部在保留的签名输入目录，不依赖该编译缓存。MM Host保留实际23700952字节
测试二进制及小收据，238534114字节Cargo缓存已清理。四个已终态且独立读回的Native59失败盘
已按exact SHA确认后清理，共402653184字节；有限结论、调用元数据和原收据保留供本轮对照。

Native61无熵v1停止日志及失败盘已在独立完整读回后按原SHA清理，释放604915272字节。
正常v1及v2失败盘也已在独立完整读回后按原SHA清理，各释放100663296字节。无熵v2通过盘保留，
但它有补充diagnostic输出，不能作为原strict restart要求的exact十二项输出parent；需由真正的
strict-only cold门产生合法parent，不删除旧输出或放宽原门来补签。

## 逐项接受范围

1.1由完整14处key gate审计、原transaction/PTE/cleanup核对闭合；1.2由既有D130-G与memory-service
唯一权威固定本地事务和认证fault的相位；1.3由原kernel Host、MM64、Native61及显式resident/PTE
闭环验证；1.4由未arm fault拒绝、armed/pending/freeze原门及entropy-core24项消费门验证。
1.5由独立无熵v2的实际签名输入、同范围完整consumer、九Ready、原finish及全窗口未CryptoReady/
Unarmed证明闭合。该项原合同不要求core先进入DegradedNoEntropy；实际Unseeded如实保留。

本change的五项有限契约已验收；正常strict first/restart、同盘NoChange、C5 2.1h、普通launch、
登录、F3和M1仍按各自原门开放，不由本记录签定。
