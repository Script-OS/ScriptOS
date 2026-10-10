# retained boot 镜像容量与准入边界复审（2026-10-04）

源码冻结基线 `c0901b1fbb1205b1f23c877830d9907712f7e3fe`。本轮优先核对正在阻塞 retained guest 的[既有 HPA 重叠项目](../../legacy-boot-image-hpa-overlap/proposal.md)，按其5项 tasks、D29/D34/D44/D50 的现行源码/历史定位和 MM-1/BOOT-1 核对18项。独立构建当前 legacy kernel 后再次确认真实 `PT_LOAD MemSiz` 覆盖 MM/IP 放置区；补明原2MiB镜像准入下界、B偏移和容量接缝。它们是同一放置问题的后果，不另开重复修复项目。本轮未改产品源码、架构正文、原 tasks 或既有修复项目状态。

当前构建的可写 LOAD 为 `[0x8509e000,0x855e5030)`，kernel 从基址到内存终点共 `0x5e5030` 字节，约5.895MiB，需要3个现有2MiB槽。平铺文件只有716,568字节，不能代表 BSS/stack 占用。原A布局的16槽已按1个kernel槽、9个镜像槽、6个普通MM池槽全部排满；在保留全部非kernel容量及当前粒度的条件下需要18槽，即至少36MiB。这是条件下界，不是已批准的扩容方案，也没有证明可以缩减/复用当前容量。

本轮只构建 legacy `sos-kernel` 和读取工件，没有构建所有服务、运行完整 loader 或 QEMU。B冲突由现有offset mapping推导；旧隔离QEMU故障仍归原 evidence，不能改称本轮主线guest复现。正式 ScriptOS Native kernel、当前签名链、登录/shell及 `/app`、`/deps` 不在此证据范围。

## 1. task/spec 与工件

[原 change tasks](../../legacy-boot-image-hpa-overlap/tasks.md)仍为0 checked/5 unchecked。1.1要求真实完整 footprint、A/B与allocator占用图；本轮补当前kernel及静态消费点，未生成全部服务工件，所以不勾该项。1.2的方案和实现、1.3的生产ELF冲突回归、1.4的完整retained guest、1.5的交付仍未由本轮完成。审计解析脚本是只读证据工具，不是接入runner的生产回归。

编译遵循当前 legacy crate 配置中的 none-elf target/固定链接脚本，用实际 rustup stable executables、`--offline --locked`与独占target；从workspace根显式传入同一linker/panic参数。没有沿[正式 Native 构建合同](../../../dev/build-and-toolchain.md)生成ScriptOS RV64 kernel/roots，也没有将此ELF冒充正式generation输入。编译的一条既有函数转整数cast warning保留，未修代码。

ELF元数据由实际 readelf/nm 输出与独立只读 ELF64 parser 对照。关键范围如下；服务行表示当前放置槽，不是本轮重建的服务ELF范围。

| 事实 | 当前工件或源码值 | 范围/含义 |
| --- | --- | --- |
| `_start` / kernel entry | `0x85000000` | 当前ET_EXEC、RISC-V固定地址kernel。 |
| text LOAD | `[0x85000000,0x85085872)` | FileSiz=MemSiz=`0x85872`，R+X。 |
| rodata LOAD | `[0x85086000,0x8509d818)` | FileSiz=MemSiz=`0x17818`，R。 |
| writable LOAD | `[0x8509e000,0x855e5030)` | FileSiz=`0x10f18`、MemSiz=`0x547030`，RW。 |
| `_bss_start.._bss_end` | `[0x850af000,0x855e5030)` | entry逐8字节清零，包含bootstrap stack。 |
| `PRODUCTION_RUNTIME_AUTHORITY` | `[0x850b1000,0x85521000)` | `0x470000`字节，实际release静态cell。 |
| `KERNEL_STACKS` | `[0x85521000,0x855a1000)` | 32个16KiB线程栈，共512KiB；不是formal栈门证据。 |
| bootstrap stack | `[0x855c5030,0x855e5030)` | linker末尾追加128KiB，`_stack_top`等于BSS终点。 |
| A MM / IP slots | `[0x85200000,0x85400000)` / `[0x85400000,0x85600000)` | 当前writable LOAD分别覆盖整MM槽及IP槽前部。 |
| B kernel memory | `[0x87000000,0x875e5030)` | 当前+32MiB映射下的派生范围，无新B guest执行。 |
| B MM / IP slots | `[0x87200000,0x87400000)` / `[0x87400000,0x87600000)` | 相同偏移下存在同样冲突。 |

## 2. 逐项判断

| 条目 | task/spec 与实现接点 | 判断和实际证据 |
| --- | --- | --- |
| BP01 | 1.1 / legacy与formal工件分型；kernel `.cargo/config.toml`、`linker.ld` | 当前release none-elf/ET_EXEC构建成功；正式Native target/PIE/relocation与RootImagePlan规则沿原formal producer，不从该构建推出formal门通过。 |
| BP02 | 1.1 /完整image footprint；实际3个LOAD | FileSiz与MemSiz分别记账，kernel跨度0x5e5030。95个实际本地compiler source依赖在构建前均已冻结，工件不是从共享root target拣出的旧文件。 |
| BP03 | 1.1 /大静态cell；`proc.rs:569–584,1995–2015` | release symbol确有4.4375MiB的ProductionRuntime；`proc::init`原地初始化该aggregate，不能当作仅host fixture或自动剥离的debug数据。本轮不建议盲目删字段/降容量，周边wait/object/lifecycle共用原owner。 |
| BP04 | 1.1 /BSS、线程/引导栈；`proc.rs:414–420,557–567`、linker `.bss` | 原线程栈512KiB与bootstrap128KiB都计入真实mem footprint；不能把128KiB bootstrap、16KiB每线程或formal256KiB不同预算混同。这里只查源/符号，不执行栈上界或启动。 |
| BP05 | 1.1 /A装载冲突；`run.sh:628–635`、MM/IP常量 | 当前kernel RW LOAD实际含两个service loader起点；MM交集[0x85200000,0x85400000)，IP交集[0x85400000,0x855e5030)。旧项目问题在当前独立工件中仍存在。 |
| BP06 | 1.1 /B offset；`context.rs:234–235,280`、`lifecycle.rs:375–395` | B把同一GPA window映射至+0x02000000，并仍从kernel GPA起点进入。对应kernel/BSS半开区间与MM/IP起点同步平移，形成两处派生冲突；没有宣称执行了B fixture。 |
| BP07 | 1.2 /flat loader不能代替不相交；`run.sh:531–539`、`entry.S:31–47` | 实际objcopy输出716568字节、不到1槽，但BSS终点仍在第三槽。flat只省去file里的NOBITS，entry仍清BSS；它不改变运行时写入区，也不授予修复完成。 |
| BP08 | 1.1/1.2 /镜像准入下界；`mmu.rs:155,356–364,531–565`、`proc.rs:2205–2227` | `IMG_HPA_MIN=base+2MiB`，map_block和process_create的原几何规则允许MM/IP两槽；这两槽现含kernel BSS/runtime/线程栈。修复需同步完整kernel保护下界和镜像放置。仅静态范围核对，没有运行map/create或写入内核，也不扩写成formal普通用户可达缺陷。 |
| BP09 | 1.3 /现有编译期断言；`mmu.rs:157–194` | 断言只锁2MiB对齐、区间和静态相邻关系，没有消费真实ELF MemSiz。它们在本轮构建仍通过，故不能作为footprint不重叠证明。生产回归仍属原1.3，审计parser不能替代。 |
| BP10 | 1.1/1.2 /MM池与旧镜像复用；`service_mm.rs:47–72` | 普通6槽池[0x85600000,0x86200000)，加CS/P3两个死亡后复用地址。它们不是新空闲槽；复用依赖退出时序，不能在初始loader与BSS阶段提前占用。未重跑既有8块峰值场景。 |
| BP11 | 1.1 /当前2MiB capacity下界 | 原11个连续区间（kernel nominal、MM/IP、6槽pool、其余7镜像）无hole，合计16槽。真实kernel需3槽时，保留其余15槽共18槽；36MiB下界只否定“保留现有容量仍在32MiB内简单平移”的方案。缩减容量、改粒度/生命周期或重构必须另取完整证据，不自动认可。 |
| BP12 | 1.2 /VS/G-stage与loader共同接缝；`main.rs:79–118`、`context.rs:227–241` | P1/P2由kernel复制，PM/MM/IP经同create primitive；A identity、B offset、cache共享与service地址同属一张静态装配图。只改runner或单个常量不能闭合原源中的create/map范围。 |
| BP13 | 1.2 /物理capacity预留；`alloc.rs:111–151`、`frames.rs:25–62,128–142` | region adapter把A/B、cache/ramdisk/clone标in-use；实际FrameLedger initialization另接5项legacy reservation。扩大/搬移必须同步两层输入，否则frame budget/extent owner与fixture不一致。这里只读预留列表，不运行frames::init或ledger。 |
| BP14 | 1.2 /B、cache、ramdisk、clone和quota联动；`context.rs:295–326` | A end=B start、B end=cache start等assert绑定当前布局；B RAM disk/clone也由allocator与offset消费者保持。36MiB不是可直接写入的常量裁决，必须核G-stage、地址表、剩余region、配额和实际场景，不能借审计算术跳过设计。 |
| BP15 | BOOT-1 /长期正式producer；Native构建合同、原C5/C7 | 正式kernel/root由canonical image/plan和typed materializer安置；本旧fixed-address修复不把A/B表移植成普通Workspace权威。legacy退役沿C6/C7，普通login/app-deps沿C5，不新造第二个布局服务或owner。 |
| BP16 | 原1.1–1.5的完成条件 | 已补当前kernel与静态占用/准入证据，尚缺完整方案、全服务工件、实际runner回归、A/B retained guest和项目交付。5项不勾；没有把独立release成功写成“OS已启动”。 |
| BP17 | 文档与既有装配修复状态导航 | 本轮末按各自commit/tasks/evidence同步Wait合同、readiness preemption、assembler传递withdrawal与replacement teardown四项导航；这些实施收据不是本轮重跑，原历史报告保留。replacement尚未解决下游消费者失效或跨条目重名键owner歧义。 |
| BP18 | 当前整机与普通consumer | 本轮没有QEMU/签名、主线MM/IP进入循环、完整shell应用或app/deps出口。源码和ELF静态冲突是当前明确阻塞，修复后仍须按原consumer矩阵取实际运行证据，不能由本报告代签。 |

## 3. 输入与证据

构建前148份输入（138 source/Cargo）保护原kernel及共享/安全/layout依赖、全部workspace manifests、linker/asm、相关合同；所有产品source/Cargo字节与冻结HEAD相同。检查Cargo dep-info确认95个本地编译source依赖已齐全。之后补静态HiveBase/service/decision消费者至161份（150 source/Cargo），标明测试后采集与当前HEAD，不把后来源码或文档状态盘点归入先前编译门。

出版时，另一实施任务正在修改 `hivebase/src/lifecycle.rs` 的guest backing初始化。本轮保全的是构建后静态盘点时的原字节；并行工作后的变化另列为当前输入漂移，不改写先前成功命令的保护记录。该文件不是本次kernel的95个编译source依赖，当前工件不受其后续改动影响；本轮也不核验或提交其修复。

原只读 ELF parser第一次把 `_start` 当substring匹配，误碰 `_bss_start`而断言失败；已改为exact优先，原失败脚本、实际观察的RC/traceback和修正后的完整输出均保留。失败发生在审计adapter，kernel构建及ELF未改变，没有重新构建来掩盖它。该失败的时间戳当时未采集，恢复记录明确为后收集；不编造时间或自动输入保护的尾部记录。

完整[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-boot-placement-20261004/manifest.json)保全ELF/flat、program headers/nm、实际command argv/RC、初次parser失败、原始输入、dep-info、只读Luna清单与状态收据。[只读核验](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-boot-placement-20261004/verify.py)只解析归档字节，不执行其中脚本或二进制。独占Cargo target与平铺输出在保全、SHA回读后清理，其他worker缓存和未提交源码保留。
