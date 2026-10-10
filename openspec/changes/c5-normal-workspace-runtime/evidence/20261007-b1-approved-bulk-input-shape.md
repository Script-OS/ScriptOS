# M1 approved source 的 bulk 输入关联

父提交 `411d82471c6d4e4dfb7962ce979fd60a7c50ef28`。本片关闭原 2.3.3 的构造输入关系门：批准的 bulk profile 必须选择同一实际 RootImagePlan/HandlePlan 中合法的窗口和 client。3.1.13 的 peer Buffer/Invocation/custody 与运行计账仍开放。

## 原边界上的修复

把 kernel 原 resident-window 机械 predicate 移到原 `RootImagePlanView`。核实际 mapping/count、page bytes、Entry/Stack/TLS/Startup/env 排除、ZeroedPrivate、RW/NX、无 source bytes 和 guards。kernel 只替换原 DMA/ordinary 两处调用，原 local-only handle 和 Secret dispatcher 保持。

原 approved local bundle 在逐项核 actual object/profile/publication 后消费这些联合事实。普通窗口要求 Ordinary、不复用 DMA mapping，并选择实际非 MM local EndpointClient；NORMAL 的 typed SYSTEM peer import 沿原 publication/operation subset 门检查构造形状。policy 的 handle 行以 record index 编排，target slot 可稀疏；slot5 正控保留。通用 ReadBorrowed/WriteTransferred 均接受，key71 不赋予 Package/Raw 业务含义，role-specific producer 的完整合同继续负责自己的窗口 tuple。

SYSTEM RawStore/Entropy 由已检查的 semantic role 选择原窄窗口合同：完整 tuple、Entry、必需 Block/RNG 依赖和 exact local client/interface/revision/rights/depth/queue，RawStore 复用原完整 storage security predicate，Entropy 核完整一页 Secret resident geometry。无新 owner/DTO/codec、预算或 runtime peer 放宽。

## 实际执行门

| 门 | 实际结果 |
|---|---|
| 原 gate + 新 slot 负控 source-v1 | RC101 /11.160868875s；0通过/1失败/205filtered，错误发布 source，合法编译 |
| 最终 source-v7 packaging | RC0 /21.718088708s；189通过/20ignored，fresh=false |
| 当前两个 Native 产物转换与完整 source Secret 控制 | RC0 /2.080792417s；1通过/208filtered，复用同最终 host binary |
| kernel BootGeneration source-v5 常规门 | RC0 /26.465988167s；113通过/2ignored/1123filtered，fresh=false |
| 同 kernel binary 的当前 Raw/Entropy actual ignored 控制 | 各1通过/1237filtered，RC0 /0.082740333s、0.062059250s，fresh=true |
| 最终副本只删除新 source checker 调用 | RC101 /4.000112583s；1通过/3失败/1ignored/204filtered，12正控通过，三个关系负控错误接受 |

packaging20ignored中，原18本片均未单独执行；新 Raw compile-input emitter 在v4单独运行1通过，当前产物/source控制在v7单独运行1通过。kernel两ignored已用当前真实parts单独执行。Native v4、kernel v5与最终v7的673输入仅新增的packaging cfg(test)文件不同，三个产品文件完全相同；按逐门实际receipt报告fresh，不能当成新的完整kernel编译或完整kernel suite。

| 保留二进制 | bytes | SHA-256 |
|---|---:|---|
| 最终 packaging host | 11159912 | `3de34f162a636ad2e7877ca5e4b83a0f44764de84986192d8840cc07a37f9ad6` |
| 单因素 mutant host | 11153400 | `38745c4e8d7b82d08bb84dda14cf5eb03201b2a27570dd67fe86c501f6a25fed` |
| kernel host | 57653464 | `d19e33b218c2c43ecd1b1d751a2eea956401a5c69422c82b890ba8238c53dfb8` |
| 当前 RawStore RV64 ELF | 604424 | `c1ec88fb2bbdc473d1a197b5dbb601b779fd3aae14fe0439749acfd65c1a137f` |
| 当前 Entropy RV64 ELF | 116800 | `fb1eaa050a312398f48d92eb107511ae1d591db92839a48fab46468a52ee7448` |

两 Native ELF 使用原 RV64 target、nightly、core/compiler_builtins、原 release/codegen/linker，RC0 /19.324621541s、14.003394792s，fresh=false。RawStore显式 pre-ELF输入2987B SHA-256 `ac119ad27f5f27a99393cb4dbf0739293722f6aa656d9fad5fecf51c6817e7e1`，完整9caller mask1/域1..9及roles6/3/8/9为synthetic checked build输入，Native后再核同metadata。Entropy未include该Raw输入，receipt中其指纹仅辅助保全。两产物10parts使用当前 handle v5/ABI13；完整 source 中两根 plan/image/context/handles逐字节保留，Raw12/Entropy20与原Secret窗口保持。完整bundle其余根/kernel及provenance policy和NativeBuild声明仍为synthetic fixture，不宣称实际SYSTEM9/两kernel/guest。

## 完整重新批准控制

60个新case保留314份 bundle/profile facts/source输出：14通过、46拒绝。两side×两generic mode×两generation、两mode typed peer和两种slot5 client为12正控；当前Raw/Entropy产物的两generation另2正控。重新批准的actual slot/mapping OOB、non-client/MM、Entry/Startup/Stack/TLS、页数、read-only、非reserved PrivateImage、Ordinary→Secret，以及两个Secret窗口的class/mode/page/slot漂移，共32个新联合关系拒绝。

原parser已禁止的X/source offset/source bytes/guards、write-only与env，共14个拒绝单列，不能归因于新门。重复owner/key顺序及DMA复用保持原machine profile合同。完整host原22个provisioning案例随suite执行，合并受控provenance输出82case/1494files；各case helper先核13份detached合法，共1066次签名验证后才调用public encoder，不借签名失败代替shape拒绝。

单因素mutant只有一个调用块变化，其余672输入全同；15case的255份bundle/Catalog/trust/13attestation输入与final相应case逐字节全同，profile facts同。保留覆盖前的逐门binary，不能使用已被mutant覆盖的共享target host路径。

## 失败记录与保全

初次v2新增测试误取SystemFixture不存在的kernel字段，E0609未执行；v6新增write-only控制误当合法parser形状，188通过/1失败，已把它归回原schema拒绝并保留日志。历史Raw/Entropy八parts来自已提交归档，原v4/ABI12；两个旧wire测试拒绝InvalidMagic，test-only只转录magic/version仍在完整输入门因ABI12被拒绝。它们均未计为当前正控，未给产品添加后向兼容，最终另建当前两Native ELF及parts。

baseline672→final673仅三个原产品文件修改、一个测试include新增，其余669原输入一致。各snapshot/driver-before/argv/env/rawCargoJSON/retained binary/caseoutputs和全部失败保留；latest own Cargo metadata union818files/2212345B，不是逐进程读取trace，external registry/sysroot及原smoke临时生成文件不构成完整hermetic快照。独立review、实际归档与自有Cargo target清理已完成，固定证据不再追加。

原[拆分审计](20261007-b1-normal-producer-follow-ups.md)继续限定范围。2.3.4 actualMM释放/退款/Ready、2.3.6 NORMAL aperture、3.1.13 receiver-local peer bulk，以及唯一provisioning、9/4完整Native组合/实际两kernel/source/privatehandoff、整代物理freeze/WiredRPC/ordinary Head launch/guest/login/shell/apps与原2.2/2.3/2.5/M1继续开放。


## 独立审查与实际保全

有限只读 review 核四个当前/source-v7 owned identity、实际5组maps/3364记录及完整 wire/input/source关联；Root byte readback6686检查/0失败。60case分为14positive、32joint拒绝、14原schema拒绝；82case/1494实际输出中的1066 detached Ed25519、epoch和对应root revision独立核验通过，未独立重算BLAKE3 key-id。15case/255同输入、12正控输出与三关系负控错误发布均读回；不新增Cargo/Rustc/产品/driver/guest执行。

新review冻结21entries/17files/1880961 logical B，原叶两轮及Root保留副本的mode/bytes/SHA全等。外部freeze4229B SHA-256 `2ac2e7e7c33c57193488be2ae5e3fdc5b62b2cebd8661d26a6a0ba3cf1c5655d`；Root report8343B SHA-256 `39c6139b931fb08145cf04d6db8c8de15ff3e3a5d4d96c8f62168904a21c68e3`；byte readback1344962B SHA-256 `55bb3b84499c8d1d3576bbf083ac741e8ac53bd777ca51f2fee146919a411dd5`。盘点器初轮oracle/root0误报与correction完整保留，Root首次retention使用不存在的signature字段而在复制前报KeyError，按实际totals schema修正重试，均属保全工具错误而非产品失败。

[实际归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-approved-bulk-input-shape.tar.xz)28442784B，SHA-256 `7332d07eaeeeb026c7adf377958c22f55a05c7b2b8b3ea169f39861b20a2b026`；14072项payload、12390项按content+mode去重的合法硬链接，manifest SHA-256 `8ed728ef9ee45b58565d85c6f0bed482a7df3c98c97794f5aa3837478531460f`。全部实际成员的mode/bytes/SHA与link target经stream回读核验后，才删除本片`/tmp/scriptos-b1-bulk-shape-target-20261007`1461文件/965610744 logical B。target与证据无inode重叠，清理后固定payload仍全等；其它agent目录保留。
