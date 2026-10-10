# Boot 内容前回收与 M1 H/I/J/K 逐项复审（2026-10-04）

冻结基线 `4d202aa822d825efe42218fd0497824cf9c619b7`。本轮核对已提交 `9fbdf63d` 的 Boot cleanup 修正12项，以及 M1 剩余 H/I/J/K 的13个实施切片。**原 P1 的内容前 cleanup 选错 wire 断点已在正式 trait 入口修正，定向 host 复验通过；正式 fork、关机、完整资源矩阵与生产切换仍未取得 runtime 出口。**本轮未确认需要另立项的新缺陷，没有修改产品实现、原设计或 tasks。Boot 修复沿 [boot-precontent-backing-cleanup](../../boot-precontent-backing-cleanup/proposal.md)，H/I/J/K 沿各原 change，不建立第二进度账本。

## 输入和实际执行

执行前冻结364项物理输入：327项源码/构建输入均与 HEAD 全等，另37项文档中22项未跟踪、2项受跟踪文件有其他聊天工作树编辑。按 sos-kernel 的 path dependencies/dev-dependencies/build-dependencies/target manifest 收集12个本地 crate；这不是完整 macro、生成器、compiler 或 registry 源码闭包证明。原测试从当前 workspace 执行，全部364项在每条命令前后 SHA 无漂移。

另冻结6项补充输入，包含 HiveBase release/旧 reset 路由、C4 verdict 和新网络修复的原实施收据；补充输入没有参与已结束的 kernel host 测试。结束后另采集5942baea的5项文件系统源码/合同/实施收据，只作关机交界的静态复核。Luna 的 H/I/J/K 清单在 bf1d1b44 采集，随后 HEAD 因网络修复推进；其10个文档的 SHA 与本轮冻结字节全部相同，不能把 HEAD 推进算作重跑。

两个定向原 Rust 测试命令使用 C4 feature、Apple host target、独占 Cargo target，实际 **19项 gateway + 1项 materializer，20个唯一原测试通过**。gateway 命令另1079项 filtered out，不能称全 kernel 测试通过；第二条按 full test name 和 `--exact` 运行一个失败回收 test。6条 OpenSpec strict（umbrella、Boot cleanup 与四个 H/I/J/K change）均 RC0。加工具链记录合计9条命令；本轮没有 RV64 check、signed generation、QEMU 或 M1 T3/T4/T6。

host test thread 的 `RUST_MIN_STACK=33554432` 是运行原大 fixture 的宿主线程配置，沿实施方已记录的环境要求；没有修改 guest stack 或用它填 J2 资源矩阵。gateway 的 FixtureTransport 和 generation 的 FixtureBootResidentGateway 是两个独立 seam，不是同一执行中接上真实 HiveBase 的联合故障闭包。

## Boot cleanup 按 task/spec 核对

表中 gateway=`crates/sos-kernel/src/boot_resident_gateway.rs`，materializer=`boot_materializer.rs`；行号来自冻结物理字节。Atlas scoped search/calls只作定位，缓存行号与物理行号有1–3行差异，incoming 两个 caller 的完整性限于其 focus closure，不据它证明全仓无其他 consumer。

| ID | 合同与真实接缝 | 实现和复验结论 |
|---|---|---|
| BC01 | task 1.1；内容前/后 owner 相位 | materializer 已消费 backing receipt 后只持 resident token 与 acquire operation；adapter 原 record 持 correlation，HiveBase 持物理 backing。修复不重造 acquire receipt、第二 owner 或持久 journal。 |
| BC02 | task 1.2；正式 `scrub_backing` trait，gateway:1185–1219 | `BackingLive/TerminalAbortAcquire` 选择 AbortAcquire，其他相位选择 Scrub 后仍由原 preflight 拒绝不合法状态。选择不是成功条件；没有把 WrongState 改成可重试成功。 |
| BC03 | exact generation/operation/identity，gateway:965–1029 | release 先核 resident generation、acquire operation 和 Journaled identity，再核 live/terminal phase。槽越界、Empty identity、错代或 cross-kind 不上 wire；不能因为先读了 record.phase 就跳过身份重验。 |
| BC04 | 原 HS release 合同；HiveBase gateway:585–600/865–944 | AbortAcquire 要求 BackingLive，Scrub 要求 ContentLive；HS 重验 binding/page/target 与无 DMA pin，执行 data-plane zero 后记录 terminal 并编码 success。这里为静态 producer/consumer 对账，未执行真实 physical zero。 |
| BC05 | task 1.3；Initialize 已认证拒绝后的 cleanup | 新正式 trait 回归在 record 仍 BackingLive 时发 AbortAcquire，observed ids为 Acquire1/Initialize2/Abort3。受认证拒绝不是 uncertain，也不是 cleanup 已成功；拒绝后下一操作仍受原 transition gate 限定。 |
| BC06 | task 1.2/1.4；uncertain 同请求重试，gateway:507–600 | PendingUncertain 只允许逐字段相同 logical request，复用同 operation id。新 journaled abort 回归观察1/2/2；token保留到 Complete。不同请求仍 WrongState，Fatal/correlation drift保持 quarantine。 |
| BC07 | terminal replay/stale/partial，gateway:1004–1010 | exact terminal 在本地重放原完成事实，不再上 wire；先前 generation/operation/identity校验仍执行。正式 trait 的 terminal/stale test及既有 cross-kind、first-page-complete/second-pending、receipt-loss tests均在本轮19项内通过。 |
| BC08 | task 1.3；semantic未初始化与 transport BackingLive | semantic trait test经实际 acquire；transport test在 adapter 建立确切 transport record，再经 trait 检查 AbortAcquire/Transport kind。后者不是完整 import-window 建造，也不是 guest 初始化失败，不能扩大其范围。 |
| BC09 | 首次内容失败的 journal seam；generation:14091–14149 | 原 fixture先获取14个 backing，首个 Initialize拒绝；`abort_prepublication` 完成14次 journaled cleanup，receipt记14页、6 mappings、6 objects。本轮独立运行通过；fixture本身不检查真实 HS wire选择或物理清零。 |
| BC10 | 本地逆序回收/代际，materializer:9820–10030 | 外部 Complete先留作move-only receipt，再消费exact leaf/prepared-map/resident tokens；完成该页后才折入digest/count并减reserved prefix。fault:3708–3776按exact scrub receipt回收 Materializing、generation推进或耗尽退役，不回到原 Reserved身份。 |
| BC11 | transport building tail / 已发布页 | materializer:9643–9719先处理未消费的 rejected backing，building tail 经同trait，live页沿原撤映射/fence/recycle链；PreparedPageMap不等于PTE V。runtime:1958–1999只让InventoryBound早期路径abort，保留transaction/source借用；已发布路径仍走typed rollback。静态核对不代签guest MM Ready/Hardware closure。 |
| BC12 | task 1.4 / 关闭等级 | 本轮20项只闭合限定host条件；实施方104项generation模块及RV64收据不计为本轮执行。原设计Validation中仍有早期“未实施修复”句，proposal、已勾tasks和新增实施段明确当前状态；该历史句需原owner整理，不能据它否定已提交源码，也不修改其文档。 |

原未修复观察见[Boot resident 审计](20261003-boot-resident.md)和[MM handoff 审计](20261003-mm-handoff.md)，不重复执行或累计为本轮PASS。此修正没有改变新 M1 Foundation/WorkspaceSeed profile或准入授权，也没有重新打开 MM 接管后的 materializer。

## H/I/J/K 按实施切片核对

四份 implementation-plan 明写 `DESIGN HANDOFF READY / runtime NOT IMPLEMENTED`，tasks 1.1–1.3的勾选只对应设计交接。下表引用其逐片合同和当前入口，T1/T2/T3/T4/T6都是待交付验收，不能因计划中写了测试名称认定已执行。

| ID / 切片 | 当前 task/spec 与前置 | 当前实现判断与必须取得的出口 |
|---|---|---|
| MT01 / H1 | revision plan:22；D137/D139、E1/F1 | assembler入口仍为boot preparation/Ready，不提供此branch/snapshot目录和operation。待同一控制域有界目录、明确强引用/lineage摘要、scope/session授权和CAS first-winner；fork不创建身份/membership，目录child closure须可枚举。 |
| MT02 / H2 | revision plan:32；E2/E3/E4、F4 | 旧 snapshot.rs:1–7/47只发旧VFS CMD_SNAPSHOT，语义create+switch。待停止writer/新mutation后的exact assembly/data/safe/env durable tuple、保留引用再CAS、caller退出仍可query原operation；未知写未终结不能取cut。 |
| MT03 / H3 | revision plan:42；H2、D4/G2 | 旧rollback.rs:1–7/47只switch旧lore根，c27 host修复也不成为多owner选择。待持久commit决定→owner幂等切根→一致barrier后admission；决定后只forward-complete或诊断停机，不恢复旧session/handles，当前凭据/membership重验。 |
| MT04 / H4 | revision plan:52；H2/H3、E4 | 尚无目标CoW分支成本/同盘保留证据。待实际charged bytes、共享refs、小改/大文件覆盖、父删除不伤子、live reader保留、满盘拒绝与fork深度读成本。物理GC仍后置，不能用逻辑删除伪退款。 |
| MT05 / I1 | orderly plan:22；D138/D139、D2、D99/HB | 当前formal HS dispatch只处理现有明确扩展，不提供MachinePower operation；HandleType没有该已激活类型。待authorized request/observe、epoch/deadline、ShutdownCommitted单向关闭准入和幂等竞争；关闭请求先accept，不能等自身退出才回复。 |
| MT06 / I2 | orderly plan:32；A4/B4/BP3/C4/D4/E/F、settled H | 当前C4 root teardown不是此停止协议。待逐owner“收尾还需谁”、必要数据flush、两侧业务cut、raw Close/flush收据及transport寿命；provider活到最后receipt消费。H未知管理决定不能Clean关闭；failure/timeout走显式Unclean，raw fail-stop保持。 |
| MT07 / I3 | orderly plan:42；I1/I2 | `HiveBase/lib.rs:750` 的旧Shutdown受feature/rotation路径限制；formal boot_kernel:2194–2249未知扩展fail-closed，不是可用poweroff/reboot。待唯一HS ResetCommit与真实同盘reboot后重登；Closed只证明此前数据关闭，store关闭后根失败不要求补持久“末尾失败”。 |
| MT08 / J1 | rehearsal plan:24；A–I/BP5及审计债务 | C4 verifier.py:1–7明确仅十一Ready与限定恢复、非C5激活，verdict test也围绕11个role。待M1公开typed harness及其正反verdict、同一Git/toolchain/ELF/trust/raw身份下D111十二项真实主链与各commit故障；跨输入日志或fake User/session不可替代。 |
| MT09 / J2 | rehearsal plan:34；J1和B4/A3/E4/F5 | 当前C4 QEMU runner:259固定512M/smp1；其存在不能填资源矩阵。待同一build的minimum/256M/512M/1G、smp1/2/4、容量/无熵/peer与provider失败，真实hart集合、帧集合、audit/transport预留守恒；host加栈不成为guest预算。 |
| MT10 / J3 | rehearsal plan:44；J1/J2适用项全过 | 删除清单及C6 Git锚点仍为计划路径。待旧断言逐行保留/迁移/取代/删除映射、实际替代证据、clean-checkout及整个C7 Git回退排练；不填未来SHA，不用兼容bridge回退，不归档secret/signing key。 |
| MT11 / K1 | production plan:19；真实J3输入 | `run.sh:258–319` 默认仍VERIFY/旧boot与固定service镜像，尚非M1唯一入口。待按实证删除清单一次硬切默认build/boot/test、旧Message/PID/W-block/FAT executable/loader authority等exact范围；新债务拆开，失败整体Git回退。 |
| MT12 / K2 | production plan:29；K1 | 尚无唯一正式默认入口的M1全复验。待clean checkout重新跑J1/J2适用矩阵，固定新的工件身份；旧阶段日志或仅test-generation可达能力不算正式完成。 |
| MT13 / K3 | production plan:39；K2全绿 | 当前设计交接不能标里程碑runtime完成。待归档可复现证据、更新唯一plan/phase/M1事实和实际限制，保留后续权威与待办；M1/C7完成也不关闭umbrella长期AUDIT/DEV/FOCUS/WASM/FINAL-2。 |

上述46片现在已有前轮33片与本轮13片的逐项审计，不表示46片实现完成。Luna只核切片/状态/字面路径；29个字面路径的存在与否有完整清单，缺计划路径不能单独证明仓库别处没有同义实现。当前入口与明确的runtime状态共同支持这些待交付结论。

## 接缝与独立债务

H2不以整个G完成为核心前置；H3的普通命令consumer才需D4/G2。I1规格/机制可先行，I2/I3必须让H管理operation终结，不需把所有H与I做整change互等。snapshot cut、branch-selection决定和storage Closed是三个不同提交事实；不能用一次raw ObjectPut或旧lore根恢复代签它们。

原 [legacy-boot-image-hpa-overlap](../../legacy-boot-image-hpa-overlap/proposal.md) 已记录旧kernel PT_LOAD/BSS与固定service HPA冲突，仍PROPOSED。其主线ELF/隔离QEMU证据按原范围解释；本轮没有构建该ELF或再次跑runner，不扩大为正式M1启动失败，也不把地址重排混入Boot cleanup。

实施方同步核对 `filesystem-instance-state-ownership` 的关机等待接缝，并已提交5942baea。旧[全局状态审计](20261004-filesystem-state.md)确认的是公开safe global owner，未确认private IPC/嵌套shutdown重入。新提交将退出批准等待的晚到FS请求改为ERR_STORE，仅保留纯mount metadata，符合原“停止受理新FS”的说明并避免递归进入FS；这5项晚采集输入未纳入20项kernel测试。本轮不代签其借用/退出guest行为，不为保留ZST adapter另造状态服务；private IPC借用与in-flight效果还需逐点核验，不能把本地RamFS移出global就声称整服务已安全。原owner的23项fs host tests与RV64 bin check收据单独保留，不计本轮执行。

## 证据与交付

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/boot-cleanup-m1-tail-20261004/manifest.json)包含输入、源码SHA、完整原stdout/stderr、实际test census、Atlas定位、Luna清单、只读verifier和发布记录。首次宽范围rg输出截断后重新读了有界生产切片；有一次误猜resident文件路径，随后定位真实fault.rs。它们只是定位记录，不是OS测试失败。

本轮仅交付报告、证据及本聊天导航：Boot cleanup改为已实施/host复验，network virtqueue按4d已提交实施收据更新（没有重跑其29项host/RV64/fence门），新增25项审计入口。原架构草稿、原任务勾选及实现文件均不归本轮提交。磁盘检查时被提醒的旧/tmp目录已不存在、无活跃该目录命令，空闲约34GiB；本聊天未清理它，只清理本轮独占Cargo target。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/boot-cleanup-m1-tail-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/boot-cleanup-m1-tail-20261004/verify.py --current
```

默认核归档，`--current`另报当前漂移，不编译、不启动QEMU。首次发布检查时，`lifecycle.rs`已有并行源码变更；9条原命令执行期间的364项输入仍无漂移，不能把结束后的当前变化算作本轮复验。已清理本轮独占Cargo缓存128,913,119字节，其他target未动。Boot host缺陷修复和M1完整runtime出口分开保留，整体OS审计继续。
