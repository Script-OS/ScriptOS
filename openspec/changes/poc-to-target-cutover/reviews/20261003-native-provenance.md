# Native notes、ISA attributes 与来源证明逐项审计（2026-10-03）

基线 `7e3f797e77971d7076acbf99c3e68c3fe32bcf4c`。按 tasks 4.2/4.3、5.3、D92 及 notes/profile/provenance 接口核对26项。**本轮未确认新的实现缺陷**；确认来源证明文档的当前 machine digest 域和当前 corpus 状态已过期，拟沿[现有 Native 接口同步提案](../../native-interface-state-reconciliation/proposal.md)补充限定范围，不直接修改实现或权威接口正文。

## 范围与证据

承接 [Native 符号/recipe](20261003-native-load-path.md)、[依赖森林与装配](20261003-dependency-native-load.md)、[Package catalog](20261003-package-catalog.md)和[启动 trust](20261003-boot-trust.md)审计。本轮补查声明、实际 RISC-V attributes、完整 self 与 detached proof 的接缝，不重复 catalog 的历史/当前恢复测试，也不把 ordinary provenance 与 Boot ELF/system-root admission 合并。

137项输入在执行前冻结；49项物理测试声明、54个 fixture 文件已逐个核对。Atlas open 后 scoped 查询有 Focus/SQLite 失败；物理文件、哈希及 `#[test]`→真实 fn 是证据权威，空查询不证明消费者不存在。盘点初稿把 packaging reexports 误写为三个 wrapper 文件，实际文件不存在；已按 `crates/packaging/src/lib.rs:37` 的直接 `pub use package_native_core` 更正，修正原因和保全范围见证据；没有声称已保全修正前的完整JSON。

实际33项唯一测试通过、无失败或ignored：原core attributes 5、三个原packaging集成文件5/5/4，shared显式启用machine-generation/raw-store-format/package-format后的过滤测试6/1/2/3/1/1。最小workspace的manifest shim直接编译原core/shared lib，packaging测试通过原样core reexports执行；38个非harness依赖tuple与根锁完全一致，不是完整production feature graph或cross验收。

共77条真实命令，14条早期失败均保全。offline metadata缺可选curve-derive、临时path/模块隐私配置错误与无feature零匹配属于harness配置/选择；没有改生产可见性或feature声明，没有联网下载。早期5项notes通过与重复执行去重，0-match/0-test不计入33项。完整argv/环境允许列表/时间/RC/原stdout-stderr/锁与修正见[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-provenance-20261003/README.md)。

## Task / spec 对账

| ID | Task / spec 不变量 | 实现、证据与结论 |
|---|---|---|
| PN01 | 4.2 / notes 的 exact ELF64 RV64 carrier | `package-native-core/native_elf.rs:350` 要求 LE、ET_DYN、EM_RISCV、OSABI/ABIversion0、ident padding0、flags RVC1、64/56-byte headers、phoff≥64且8对齐、1–256个PH。原 header 负例覆盖这些当前字段；不是指令行为证明。 |
| PN02 | PT_NOTE 几何与总容量先有界 | `:171` 仅从 PH 定位，累计≤65536、每段非空、R、align4、offset4对齐、file/memory length相等，checked file range。原 segment/bounds/padding 负例通过；PT_NOTE的VA不参与执行映射证明。 |
| PN03 | note envelope、owner、padding精确 | 同 parser 按12-byte前缀/checked align4读 name/descriptor，补齐bytes须0；owner为 exact `ScriptOS\0`。GNU type3非空build-id只作诊断；未知owner、GNU property、未知ScriptOS type拒绝。 |
| PN04 | 两个 mandatory note 各唯一 | 同 parser 拒绝 ABI/imports 重复或缺席、末尾短record及imports摘要不符，不以sections补救；真实carrier/去除全部sections的对应测试通过。 |
| PN05 | ABI descriptor 是结构声明 | `shared/native_notes.rs:55/110` 固定256bytes、reserved0、roles/link-model、非零IDs、Entry role/contract iff、当前 kernel/trap/startup revision。未知非零profile身份可被codec接受，支持性另查；旧 KernelABIRevision=7 的正文漂移归原提案，不重复立项。 |
| PN06 | imports ordinal 是 exact permutation | `:144/218` 固定24-byte header、4-byte record、0–64项、exact total与完整canonical content表；ordinal唯一且范围0..count-1，只允许mandatory RuntimeCode。slot排序不要求DT_NEEDED ordinal也排序。 |
| PN07 | encoder 失败不写输出 | `AbiNote::encode`、`encode_imports` 先检查完整输入与容量，才fill/write；晚期坏记录、短output、64项边界、截断/unaligned测试实际覆盖，不新增镜像实现的测试。 |
| PN08 | 声明摘要按完整 bytes 分域 | imports 和 service requirements 用不同域+u64LE length+完整编码。`native_elf.rs:268` 按manifest选中 service mask重新canonical编码，empty集合也有合法摘要，不含实际provider、Endpoint或budget。 |
| PN09 | note 与 manifest 为同一 raw ELF | `check_manifest` 先核ordinal/raw length/ObjectHash，再核全部Executable profile/role/contract字段及完整选中imports；不同raw对象或未覆盖mask拒绝。通过这一步不代表全包合法。 |
| PN10 | full self 使用 exact 全部不可变对象 | `check_package_contents(:48)` 要求objects数量exact，先由manifest检查全部hash/length与self契约，再遍历所有executable variants，同一raw slice供notes/dynamic/recipe。WASM variant明确返回UnsupportedFormat，不能静默跳过后promote整包。 |
| PN11 | 声明一致不能覆盖实际动态/入口事实 | 同入口联合symbols、完整ContentAbiContract imports/exports、load recipe与Entry role；实际测试诚实rehash协调修改note/manifest仍因真实symbol、入口或权限拒绝。完整dynamic/relocation算法沿既有Native审计，不重复声称新执行证明。 |
| PN12 | 当前支持集逐ELF与 full self 组合 | `native_profile.rs:13` 先full self，再shared supported IDs/features0、attributes、TLS symbol gate；`shared/native_profile.rs:43`要求既有精确target/NativeAbiId/loader/ABI requirement/derived policy。EntryContract是app专属，不强制全机同一ID。 |
| PN13 | attributes 是唯一有界 PH 载体 | `native_attributes.rs:24` 要求唯一PT_RISCV_ATTRIBUTES、R、align1、VA/PA0、file=memory、非空≤1024及checked file range。缺项、重复、权限/几何反例与full/sectionless实样通过。 |
| PN14 | attributes vendor/file/tag framing 封闭 | `:57/158` 接受A、单一riscv vendor、单一Tag_File及exact length；tag严格递增，ULEB32最短、至多5byte且末字节范围正确。stack-align缺省/声明只能16，unaligned-access缺省/声明只能0；未知tag拒绝。 |
| PN15 | ISA attribute支持的是有界子集 | `:102` exact rv64i2p1基底，已列extension/version不得重复/未知，RVC要求c2p0或zca1p0。当前spec允许代码使用平台能力子集，因此没要求每包同时声明全部M/A；没有从attribute推断不执行特权CSR或证明机器码符合声明。 |
| PN16 | NoTls 不靠声明单独成立 | profile helper与既有recipe共同拒绝PT_TLS、TLS relocation与STT_TLS import/export，连未用symbol也拒绝。原属性 tests 与 supported-profile 联合测试执行；未新跑所有TLS/dynamic专项，完整覆盖沿此前Native审计。 |
| PN17 | strip 改原始身份，仍可读程序声明 | 原carrier与六组consumer/provider full/sectionless都可被对应checker读取；strip后使用各自重新计算的manifest与proof。不能因语义看似相同沿用旧ObjectHash、self revision或签名。 |
| PN18 | provenance record 有唯一固定 framing | `shared/build_provenance.rs:155` 固定SOSPROV1/512bytes/version1/Ed25519、signed384、signature64、flags/reserved0、非零epoch/digests/keyID/signature；parser拒绝reserved与零signature。不是可扩展policy字段或可执行包标记。 |
| PN19 | 签名绑定完整签名前缀 | `:235/263/326` 固定signed prefix与完整build输入digest，selected当前key调用`verify_strict`；payload/signature bit flip拒绝。source/compiler/environment摘要只绑定签名者声明，不证明构建真实或hermetic。 |
| PN20 | epoch/roster/expected revision 独立输入 | verifier拒绝空/超8/重复/不可解析roster、未知key、错epoch/revision；keyID按公钥的既有专属域派生。`native_elf.rs:127`先重查full self，再从同一manifest重算expected普通revision，不让proof选择它。 |
| PN21 | VerifiedBuildProvenanceFact 不授予执行权 | 私有constructor/fields在验签后绑定expectedrevision/epoch；payload getter仅观察。单独full-self/provenance入口未包含supported-profile gate是已明确分层，实际准入消费者还需联合profile，不认定为绕过。 |
| PN22 | 一个 self 可有多个证明，Entry正文仍属于self | 实际六组签名/源记录和第二次同self不同记录的proof验证；完整EntryContract对象改变会改变revision，valid签名不能使坏Entry正文合法。SYSTEM-root namespace负例与诚实重签坏OSABI仍被普通full self拒绝。 |
| PN23 | 4.3 / provenance policy 是同一generation分量 | `machine_generation.rs:82` private checked policy：epoch非零、1–8项keyID严格排序、可解析key，与boot两表的public/keyID任意碰撞拒绝；编码16+64×count=80–528bytes，短output零写入。public key fixture必须由外部测试roster显式选入。 |
| PN24 | 当前 machine digest 必须匹配唯一v5 | **P2 文档漂移。** `build-provenance-v1.1.md:124`在当前说明写v4；实际常量`:26`与canonical`:437`为v5，含完整provenance分量、service policy及104-byte CatalogBinding；machine设计明确禁止v3/v4回退。拟沿原接口同步提案只修这一当前说明及引用。 |
| PN25 | 当前corpus与已关闭task不可写成未准入 | **P2 证据状态漂移。** provenance文档`:179`仍称fixture profile未准入、4.2/4.3开放；原supported-profile test核六组真实包，actualprovenance核六份签名，tasks4.2/4.3已勾并保留历史§85–88/96–97。拟扩大原证据同步范围，保留带日期checkpoint及M1运行期义务。 |
| PN26 | 5.3 / current admission与历史/运行授权分开 | core record `:95`联合profile/current proof及原始storage mappings，candidate还要求exact policy snapshot；`dependency_bindings.rs:274`逐包联合profile/proof，`package_raw.rs:745/770` current path验proof及full profile，historical模式保留历史完整性。catalog持久/claim/Endpoint事实由原审计持有，本轮只核接线，不重跑其tests或代签publication/login/shell及普通/app/deps运行。 |

## 确认结论与剩余门

PN24/25为当前接口副本和证据状态漂移，不是新的验签/authority绕过。拟同因补入现有 `native-interface-state-reconciliation` 的proposal/design/tasks，全部实施任务继续未勾选；保持SOSPROV1、Native/profile IDs、machine v5、信任表、fixture及签名工件原样。

声明读取、full self、supported profile、current provenance、stored bytes、publication、部署授权及实际执行分别有独立owner。前四门通过不能把待实施的普通SYSTEM/User launch、MM layout/seal、StartCommit、登录/shell、VFS/Env与 `/app`/`/deps` 视作完成。本轮没有QEMU、cross编译、重建corpus、访问外部私钥或修改OS实现。

保留原34项foreign tracked改动，仅增报告/证据、补充原提案范围及两处精确导航。专属Cargo target在封存证据后清理；当前C4出口、长期task VERIFIED和C5 apply均不由本轮host复验改变。
