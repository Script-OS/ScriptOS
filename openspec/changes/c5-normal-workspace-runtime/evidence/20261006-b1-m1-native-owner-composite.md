# B1 2.3：原 native owner 的双本地闭环

## 交付范围

固定父提交 `dc5840965e279785948c01fb6c19b8212a93366e`。`2.3-native-owner-composite` 已先登记 Pending；本次与 `2.3-kernel-identity` 共同闭合。整体 B1 2.2/2.3/2.5、实际九/四根唯一 producer、启动资源 freeze、B4 NORMAL activation 和两 guest 运行继续开放。

原 `BootPrivateHandoffOwner` 保持一个 machine owner：唯一 immutable parent 在两个固定 local slot 之外；handoff/resident reservation 和原 resident ledger storage 各自承接两个 physical workspace。原保护态 policy/actual kernel pair 决定 SYSTEM/NORMAL route，完整 M1 九元组穿过真实性、planner、mapper、execution record、Bound 和 terminal。logical workspace 11/12、physical slot 0/1、VMID 1/2 分别比较，不相互代替。四类 kernel FrameLeaseId 使用该 local 原 control token 的 checked allocation epoch，拒绝串用 parent epoch 或 peer 的 lease。

原 `prepare_kernel_handoff` 的实际 `commit_aperture` 与 source 的 Unused→Borrowed 共同发布；没有独立可调用的 Borrowed setter。原单次 physical discovery 后保留两个独立 inventory phase。stopped trap dispatch 核完整 hgatp（含 VMID）、hart、physical slot/generation、root 和 execution record；wire argument 不提供 owner selector。SYSTEM driver cutover 使用 reader 已 quiesced/retired 的原事实，parent bytes 的最终释放另由两项合法 source closure 控制。

成功与 rollback 沿原 typed preflight→revoke/fence→source/inventory/session/ack 的不可失败 tail。第一侧关闭时 peer 保持 Borrowed、parent 保持原 reservation；第二项合法 closure 后原 sealed reservation scrub/free 一次。SYSTEM 失败且 NORMAL 仍 Unpublished 时，Unused NORMAL abort 和 parent release 在同一 terminal 的所有 fallible preflight 中准备，不伪造 NORMAL kernel receipt，也不把 fallible abort 放在 ack 之后。machine operation floor 第一次激活后，第二侧只消费同一非零 floor；仍拒绝漂移 floor。

SoS M1Local 通过原逐字节真实性、完整身份、root policy/固定对象顺序、actual kernel plan、placement、范围和页表 arena 校验后，返回原 authenticated planner 的 Prepared。删除此前明确的 NativeNotAdmitted；原入口仍核 protected PrivateSourcePresented 的编译合同，然后由原页表/relocation/satp 路径消费。合成编译输入本身不授予 HiveBase 批准或 source loan。

## 原 HS 栈合同

原 owner cell 逐字段初始化，避免在 HS 栈上构造/复制两 local owner。single 和 M1 都先完成 preparation、返回 scratch，再以独立 `publish_local` frame 发布 SYSTEM；该 frame 返回后才进入 VS。原 whole-attempt deadline 在 preparation、publication 前后核同一个 started 值。没有扩栈或另建 continuation owner。

沿原 `verify-formal-abi.sh` 的 none-elf HS target/flags 构建 canonical ELF。原 assembly contract、callgraph、未知 frame 拒绝和 128KiB 上限不变。M1 parent 最大 update 为 `2×64MiB+8191`，pinned BLAKE3 1.8.6 的 portable 二分递归需要 conservative 18 active frames；原 single bundle 的 17 frame 不能覆盖该输入域。新增域表达式漂移拒绝控制。

原完整栈证明最终为 **124208/131072 bytes，余6864 bytes**；不是某个 Rust 子树的栈数。retained ELF 928488B，SHA-256 `b35bd8d57845c1979ed1af019d0d5b2ffbd83af4b407d3a2ef03d1fde4496319`；本次 Cargo artifact 对应的依赖 `libhivebase-43cc969f2db55a43.rlib` 4372280B，SHA-256 `bc53858b49c7ddd522ef33822bcb260b66817093a03464c679f41186b86ae62b`。原 gate 对 retained ELF 再跑 exit0，11项合同测试 exit0；review agent 独立复验同一 ELF 得到同值。早期 PIC boot 候选与旧 intermediate 栈数不计为此证明。

## 验收结果

| 最终控制 | 结果 |
|---|---|
| 原 source/kernel/ledger/reservation/inventory/typed closure 的 host bridges | 16 个独立 exact 进程，各1 pass，全部 exit0 |
| SoS original M1/default bootstrap fixtures | 14/10 pass，两个 exit0 |
| 原 canonical HS ELF gate 与合同测试 | 完整124208B；11 pass；两个 exit0 |
| 实际 ScriptOS Native HiveBase formal-boot+C4 库 build/default check | 两个 exit0 |
| 实际 ScriptOS Native SoS SYSTEM/NORMAL M1、原 C3 ELF build | 三个 exit0 |

40 host executions / 30 distinct Rust test names；另11项 Python HS tests。原 host serial suite 是补充控制，**206项=199 pass/7 fail**，不称全量通过；与固定旧 device 源在相同桥接下的七项单测一一匹配。原 epoch7 fixture 对 epoch1 grant、旧 PLIC enable-word/duplicate source 假设、floor 激活后再次 register 的旧顺序分别产生 InvalidLease、断言或 WrongState。另列 `2.3-device-test-fixtures`，不在当前产品片修补。该基线仅替换固定旧 device 本体，保留相同 host 桥接和当前平台消费适配；包含一处 test-only register-index panic 诊断。两份 baseline 与 dc584 原源码的完整 byte diff/分类保留，不能称整个原仓库的纯基线。其旧日志只保留 Cargo outcome，未记录 shell exit；最终16项已逐项保存 argv/env/exit。

16项包含两侧实际 prepare/materialize/commit_aperture/record/fence/source terminal 的组件控制、两种关闭顺序、第一侧 peer-live 拒绝释放、wrong peer Bound 的零副作用后合法重试、SYSTEM rollback+Unused NORMAL 的联合 terminal、两种 source closure/Unused abort 顺序、actual pair 与 signed plan 漂移拒绝、完整 receipt tuple/hash/原序列比较、same-PPN wrong-VMID/wrong-hart stopped-frame 拒绝，以及 simultaneous reservation/lease/quarantine。

host harness 保留原 allocator/FrameLedger、source/approval、mapper、receipt、inventory 和 resident 模块；boot queue/CSR/hart/MMIO 为桥接，RISCV-only owner/真实 sret 与物理 fence 不在 host 中执行。测试用实际准备的 record 状态不能代签真实 guest。完整 Native 库/boot ELF 编译覆盖该 production owner。SoS 页表 fixture 核两侧原 Prepared→原 commit，不能代签完整 producer。两个 Native M1 ELF 使用之前 retained synthetic 9/4 pre-ELF include 输入，尚未绑定当前真实九/四根资源及完整 provisioning。

保留 SYSTEM ELF 2425008B / SHA-256 `75de9d7395c5f68417b8f07849c45774786114a9727957a06cd52fcde7284466`；NORMAL ELF 2421624B / `f42205e19616a6d178f1c7c7571a70deed510c2c09ae107af1fdfaad634db71f`。两侧分别在下一次 overwrite 前保存 artifact 和 raw `.d`，加入 exact include 输入。原 C3 ELF 2468304B / `7dce180715f624a5811d589d6443d7d46b78f328d21007e00cedac60abc6a471`。正式 HB PIC 库3918632B / `038a940deb3df51ad935f341c7a1e7fe1497aa471d9a0924cbe17d028cc7b78a`。不以历史 top-level rlib 代替当前 Cargo dependency artifact。

## 固定证据与限制

Archive 信息在末节固化。包含 fixed parent/最终15个产品源、原配置/合同、host bridge 完整源码及变换、final CLI/env/exit、raw Cargo JSON/logs、两侧 include 和 ELF、canonical HS ELF/依赖 rlib/gate output、raw `.d`、compiler-input hashes 与固定源码 join、所有失败控制和 Luna QA。六个 cross target-state `.d` 快照以及最终 host/helper `.d` 以实际 package/cwd 解析；未改 repo compiler input 逐字节等于父提交，owned input 等于最终源码，missing0。target-state depfiles 与 Cargo artifact join 不声称 process-level read trace。

host stable1.98.1、Native nightly-2026-07-20，locked/offline、自有target、jobs2/incremental0、64MiB compiler stack。helper lock 的32个非自身 `(name,version,source,checksum)` tuple 与仓库锁全等；5个 dependency array 因 workspace/feature resolution 不同，原值保留，不宣称完整 package record 全等。Luna 独立核 final16日志/退出码、旧七项 failure signature、helper源码快照及锁。SoS host源码后仅同步两处注释，最终三个 Native build 使用该最终源码；不扩大 host 的运行证明。

开发失败均保留并排除最终计数：raw M1 lifetime 首次编译错误、in-place/entry scratch 栈超限候选、PIC HS assembly不匹配候选、错 llvm-readelf 路径、初版 reservation 测试仍用单侧 free-count/错误 backing 地址的断言、SoS test 引用不存在 accessor、capture lexical `../` Git path、最终 HS test 首次遗漏 CLI 参数。后两项为 evidence runner 错误。没有把这些日志作为完成验收。

## 后续范围与磁盘

独立登记 `2.3-sealed-source-projection`：immutable sealed parent 的 canonical facts/slices 在原 owner 中复用，消除每个合法 resident 请求的多次整源 parse/hash；首次真实性、actual pair、full tuple、reservation/source 生命周期和释放后拒绝必须保持。预算/实际规模 deadline 仍归资源 startup，不能从静态成本直接判断 guest 超时。

清理和 archive 回读事实在末节记录。当前完成后继续原 M1 的资源 startup、唯一 producer 与 NORMAL activation，不勾整体 M1。

## Archive 与清理回读

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-native-owner-composite.tar.xz)：**27769192 bytes / SHA-256 `8a2baac49d096902a592cd302ee0f1e91a9644a2002c39cc650fac46c3aa6e36`**。2568普通成员，2567 payload files，共221049644B；所有成员与逐文件 manifest 均已回读相等。归档内 report 是 archive 固化前的 draft，外部本文件记录归档自己的 hash，避免循环自引用。

保留所有最终 ELF/rlib、raw `.d` 和 input hash 后，删除本轮三个自有 Cargo target：588/1432/666个 regular files，清理前共 **1742159872 allocated bytes（约1.62GiB）**。这是删除前 allocated 统计，不保证 APFS snapshot/shared block 的实际回收量；没有清理其他 agent 的 target。
