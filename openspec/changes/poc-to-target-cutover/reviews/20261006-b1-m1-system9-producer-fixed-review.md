# SYSTEM 九根组合：固定实现审计

本轮接受 `e50a43a8d4ce8ed4d88aedc379c2bfdecc708fe1` 的 SYSTEM 九根局部生产闭包。原 PM/MM/Audit/Block/RNG/RawStore/Entropy/Package/Assembler owners 从同一输入生成实际 ELF、完整工件和 pre-kernel 源码，独立重建与回读通过。没有确认需要修改的本片产品缺陷。

同时确认了真实启动的资源边界：源码回读使用的合成 resident ceiling 为每根256页，Audit 的实际初始映射已有352页，RawStore已有950页；RawStore的preserve850页也超过fixture的512页。该源码只能证明结构与摘要投影，不能作为可运行的内核预算。实现证据已明确说明，实际初始映射预检纳入原 B1 2.3 继续处理。Root只写审计与证据，不直接修改产品；完整启动、登录、shell、`/app`、`/deps` 未获验收。

| 原 task/spec | 逐项核对 | 当前判断 |
| --- | --- | --- |
| B1 2.2，无环构建与同一 provisioning | 原输入先于ELF；固定image objects、同workspace/generation、非零identity/charge与同epoch。复用原RawProfile与Catalog，未引入第二policy/registry/runtime owner。 | SYSTEM局部闭合；唯一机器provisioning、NORMAL四根与两kernel仍开放。 |
| B1 2.2，SYSTEM九根完整工件 | 原九owner的getter每次重验；顺序为PM/MM/Audit/Block/RNG/RawStore/Entropy/Package/Assembler，36原对象和9detached provenance分开输出。 | 九份实际ELF到45 binary parts及9facts通过；没有把facts误计为二进制part。 |
| B1 2.2/2.3，实际角色、placement、依赖与Raw语义域 | roles `[1,2,3,4,5,6,7,8,11]`，objects `[3,7,11,15,19,23,27,31,35]`，deps `[0,1,2,4,4,12,20,36,164]`。固定MM/driver所消费的Raw6/Audit3/Package8/Assembler11，Package mask7、Assembler511。 | standalone的合法非序数roles在此组合拒绝，不能误接固定runtime表；其他ordinary/normal caller的grants与transport未交付。 |
| B1 2.2，Catalog、完整profile与provenance来源 | Raw/Package/Assembler使用同一200B readonly metadata与完整RawProfile；Package/Assembler Catalog相等。外部独立roster/epoch须与Package StartupData逐字相等，再对九份记录按重新核验的PackageRevision验签。 | 原owner没有缓存机器批准；final Manifest/source仍须复验同一roster/epoch及key role collision。公开fixture不是唯一机器批准。 |
| B1 2.3，Block/RNG本地合同 | 复用原C4 owner/getter；actual role4/5、MM v3、5handles、两页DMA、Ready一致；新增target门拒绝M1缺c4-memory-import。 | 局部合同正确，无新Ready域或driver wrapper；不代替实际MM materialization、跨VM传输或guest DMA资源验收。 |
| B1 2.3，实际工件资源预检 | typed memory profile只检查结构；实际RootImagePlan显示Audit与Raw超过fixture。原kernel verifier仍按实际virtual/preserve/resident与workspace限额拒绝。 | 不能使用本fixture启动；原2.3继续完成初始plan预检与全代资源核定，未提高baseline。 |
| B1 2.5，seed与整代失败边界 | 本片没有交付authenticated source lease、完整初始grant/handoff、seed失败consumer或guest故障注入。 | 保持开放，局部producer成功不能勾选。 |
| F1/F2/BP3及终端/shell/app验收 | 本片只生产初始根；原Assembler在Ready后尚待普通launch/loader consumer与User admission完整接线。 | 登录、shell、普通应用、`/app`和`/deps`真实运行仍待后续共同交付。 |

组合只新增一个持有原artifact的owned value。构造前核九项object、stack页对齐、deployment与epoch，避免解析ELF后才发现跨组混合；构造后仍调用九个原getter与原BootServiceSet检查。字段私有，公开getter只返回只读引用或原Copy profile；没有可写artifact窗口或从一次验证结果推断后续批准。

实际角色固定来自现有QEMU M1 runtime合同。RawProfile仍保存九个语义caller域，未将domain编号或表序号当成实际role。Package的三读mask与Assembler的九项preparation mask必须精确相等；SystemAudit的权限来自同一已检查profile。各root使用自己的identity/charge revision，但组合只要求非零，并没有新增全机统一revision政策；最终Manifest负责相应批准。

`verify_provenance`重新取得九个profile，并从实际Package plan/image读取StartupData。要求roster长度、严格key_id排序、每项key_id/public_key和epoch与外部输入全等；外扩的排序roster、未知Assembler signer和epoch漂移均拒绝。签名key没有自行选择trusted roster。源码依据为 [组合构造器](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/m1_system_boot.rs:51)、[原owner复验](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/m1_system_boot.rs:194)、[独立roster复验](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/m1_system_boot.rs:297)；固定行号和文本在归档中保留，后续工作树变化不改变证据。

Block与RNG没有新增业务执行路径。Block的DMA与stack为SystemSecret，direction Bidirectional；RNG的DMA为Ordinary，direction DeviceWrites。DriverPrivateBounce描述DMA用途，与memory security class不是同一个分类。独立wire回读核对唯一两页zero-file DMA LOAD、实际mapping index与class，两个driver均无Bulk profile。原Ready与5handles由actual用例核验；新compile_error只补M1必须有原MM feature的target门。

Root在固定隔离目录独立执行13条最终Cargo控制：两个exact host test各1 passed/0 failed/0 ignored，七条原正式cross配方构建九ELF，两条缺MMfeature各specific RC101，再对独立typed crate生成lock并locked运行。最初typed crate位于仓库scratch内，漏写自己的`[workspace]`，generate-lockfile返回RC101；保留初始runner、manifest、main与日志后仅修审计manifest。因此本轮实际总Cargo命令为14，不能遗漏初始失败，也不把它算成产品测试失败。输入collector最初把相对`src/main.rs`归到frozen仓库目录，修正为实际typed crate depfile owner后通过；初始collector源码与错误说明同样保留，没有重跑已通过构建。

原七条配方分别用于PM/MM普通linker、Audit专用linker、Block/RNG driver linker，以及RawStore、Entropy、Package、Assembler的原linker。每条codegen字符串逐字核对固定`verify-formal-abi.sh`；Package单独使用alloc/fat LTO/embed-bitcode，其余core/compiler_builtins。stable与pinned nightly-2026-07-20均使用独立target、locked/offline、jobs2/incremental0，并移除继承的SCRIPTOS和跨目标flags。没有执行完整formal脚本或套用其他root的linker。

Root的actual用例验证旧C3/C4 Raw ELF、完整profile漂移、旧C4 MM artifact、错driver、stored profile漂移、两侧Catalog不一致、未知signer及外扩trusted roster的拒绝。正常9ELF生成45parts与9facts。原typed source另经独立host编译运行，核对9roles/deps、36对象digest、9PackageRevision/Ready、显式memory和pre-kernel stack/page-table参数。通过原RootImagePlanView读取实际映射，并调用原MemoryPageLimits::fits_within，证明结构接受后Audit/Raw仍不符合该fixture。

独立ELF/plan wire解析检查OSABI0、RV64 ET_DYN、无非空REL/RELA与无INTERP、LOAD权限和原linker窗口。RawStore/Package/Assembler唯一readonly LOAD中的完整200B metadata全等，SHA256 `64740f2452dcc689fe6bac4eeb83abc4a44f57f51eedc19996ec8edf742f2877`，包含roles6/3/8/11和全部九caller rows/reserved bytes。新生成的9ELF、54工件/facts和两份源码共65个文件与peer固定归档逐字节相等。

| root | plan / image B | virtual / preserve / resident页 | SystemSecret B | fixture是否容纳初始plan |
| --- | --- | --- | --- | --- |
| PM | 384 / 32768 | 26 / 16 / 24 | 0 | 是 |
| MM | 448 / 634880 | 189 / 153 / 187 | 0 | 是 |
| Audit | 448 / 32768 | 354 / 344 / 352 | 0 | 否，resident超96页 |
| Block | 512 / 57344 | 35 / 19 / 33 | 73728 | 是 |
| RNG | 512 / 49152 | 33 / 19 / 31 | 0 | 是 |
| RawStore | 640 / 823296 | 952 / 850 / 950 | 3067904 | 否，preserve超338页、resident超694页 |
| Entropy | 576 / 86016 | 42 / 19 / 40 | 73728 | 是 |
| Package | 512 / 589824 | 179 / 111 / 177 | 0 | 是，仅初始plan |
| Assembler | 576 / 86016 | 98 / 75 / 96 | 0 | 是，仅初始plan |

这里的页均为4KiB。九根static mapped合计7741440B/1890resident页，其中SystemSecret3215360B/785页；preserve1606页，virtual1908页含18guard页。RawStore576页staging和两个driver各2页DMA已包含在mapped中，不能重复加。该workspace的16384/8192/4096页fixture可容纳这部分总数，但不能覆盖每根的超限，也不能据此批准整个workspace。

Package持续verifier heap另为2097152B/512个MM页；Assembler准备临时heap另为196608B/48个MM页，Ready前释放。这些不在static plan里，kernel、页表、HiveBase、私有handoff和NORMAL侧也没有计入。本轮未声明动态heap、DMA resident capacity、真实reservation/commit或generation资源freeze已通过。实际资源依据为 [结构memory绑定](/Users/lordcasser/workspace/projects/ScriptOS/crates/shared/src/boot_policy.rs:677)、[M1局部结构检查](/Users/lordcasser/workspace/projects/ScriptOS/crates/shared/src/boot_policy.rs:989)、[kernel真实plan预算检查](/Users/lordcasser/workspace/projects/ScriptOS/crates/sos-kernel/src/boot_generation.rs:2480)。kernel原检查累计private+zeroed为preserve，加immutable为resident，逐根及workspace拒绝BlueprintCapacityExceeded；不放宽该门。

公开fixture使用signing seed0xA5/trust epoch7、九semantic domains `[90,10,70,20,80,30,50,40,60]`、Catalog146B、workspace/gen/identity/charge均1，以及synthetic NativeBuild/provenance。它证明明确输入的内部一致，未绑定唯一机器的实际Git/NativeBuild来源或最终trust policy。Root没有访问protected启动key。

peer原tar为1858248B，SHA256 `80e0d04b9dcbb0706b42d7c94854751069892bd7f0ba0fc2738c4a60fcf4a7b5`，711ordinary members/710payloads/17320495payload B；全部成员大小与SHA回读通过。201个compiler-reported repository inputs逐项与fixed Git blob相等。peer packaging完整166 passed/16 ignored、actual1与18条历史Cargo结果另行保留，没有计入Root的2个测试，也未宣称其ignored全部运行。

Root固定输入共480份、11881600B，包含原task/spec/构建合同和kernel预算检查。301份raw depfiles保全165个repository joins、958个external hash-only、38个Root-generated compiler输入、0target-generated、0unresolved；相对typed main token按对应depfile owner解引用。Luna的首次QA误找baseline-inputs目录并误读target_generated类型，初始结果保留；按fixed-inputs与实际dict schema修正后，pre-cleanup独立QA通过。4个test/compiler binary只记hash。外部缓存/toolchain没有保全内容，不宣称环境hermetic，也不把所有selected input说成compiler实际读取。

归档与清理：[固定证据归档](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-m1-system9-producer-fixed-20261006.tar.gz)：6343220B，SHA256 `7e59a7fa166bec9634857dce00ba8cc223a374b8add8ae6597399f441bd205c5`，1107ordinary members/1106indexed payloads/29259394payload B，全部成员逐项大小/SHA回读相等。清理前版本为6342771B/SHA `c2210b5374e1c3010ccedd84ad94b298a837887156bb8555c8d8d77382f3bb8e`、1106/1105/29258518B；严格核对2818个自有inode后，只删除本轮唯一/tmp目录，释放1202120094logical/1214681088allocated B（约1.13GiB），其中Cargo logical1190238494B。加入清理收据后重包得到本处最终版本，不将它称为删除前版本。payload清单不自索引，也不包含外部report/manifest。Root产品修改、protected key访问及foreign target删除均为0；实现方WIP与插件目录未触碰。。

[外部审计清单](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-m1-system9-producer-fixed-20261006-manifest.json)联结固定输入、peer归档、Root执行、ELF/plan/typed source与清理。最终独立QA、publication及goal-progress收据生成于固定归档后，另在scratch保留，不声称位于本tar内。

完整B1 2.2/2.3/2.5仍未勾选。下一步按原2.3继续真实initial-root memory preflight，随后审NORMAL四根、两kernel、唯一provisioning、source lease/grants/Ready/handoff，再接普通launch/loader、登录、shell、应用namespace/direct deps与guest。前序formal PID/裸地址债务继续单独处理，阈值没有提高。整个OS审计目标保持active。
