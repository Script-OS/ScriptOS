# D121 平台资源发现与清单逐项审计（2026-10-03）

基线 `a70f509cb90a4c4754f772c146828c24535a51c6`。按 D121、DEV-1 inventory/consumer slice、MM-1 账本边界及 BOOT-1 bind/freeze 顺序核对28项，确认四组 P2：[DTB 严格准入](../../platform-dtb-structural-admission/proposal.md)、[RAM 联集保留区覆盖](../../platform-reservation-ram-union/proposal.md)、[拓扑/IRQ 节点保留](../../platform-inventory-node-retention/proposal.md)、[MMIO 页 owner 隔离](../../platform-mmio-owner-isolation/proposal.md)。均 PROPOSED、未实施；未改 OS 实现、原 tests、架构正文或 task 勾选。

## Scope and evidence

[D121](../../../../docs/decisions/D121-dtb-resource-adaptation.md)、[QEMU 平台](../../../../docs/platforms/qemu/index.md)及[设备权威](../../../../docs/architecture/system-services/device-and-resource.md)持有目标语义。umbrella 没有独立 specs/ 副本，按现有 plan/tasks 与上述权威正文对账；不伪造一份新 spec。先前 [Device](20261003-device-irq-dma.md)、[Boot trust](20261003-boot-trust.md)、[resident](20261003-boot-resident.md)明确未重证 parser/全部 RAM/hart，本轮补这个接缝，不重复其全部测试。

Atlas 已先 open 后 scoped search；缓存行号落后，物理源码/SHA 是本轮行号权威，空搜索不证明无 consumer。实际执行原 platform.rs 的18项内建 host tests及原 shared 平台 digest 的3项，均通过；harness 按 path 编译未修改的 parser/state machine，无 runtime stub。额外实际链接同一 harness rlib，进行20个 raw DTB fixtures、一个相邻 RAM 纯 ledger 对照和一个 QEMU export 对照，共22条观察。FrameLedger 按 path 编译原源文件；消费者 projection 是从 frames.rs/alloc/context 逐值抄取的初始化输入，不是执行 frames::init 或发布 runtime POOL。

测试冻结79输入；observer 前另冻 context.rs，80输入全程稳定；最后为解释 trap 错误终局另冻只读 boot_kernel.rs，最终81输入。实际 argv、输出、全部 DTB、源切片及版本记录见[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/platform-inventory-20261003/manifest.json)。独立 Cargo.lock 的相关第三方/shared 版本与根 lock 一致，blake3=1.8.6；stable host/offline/cache 显式绑定。20项修复 tasks 全未勾选。

## Task / spec 对账

| ID | Task / spec 条款 | 实现、证据与结论 |
|---|---|---|
| I01 | DEV-1 / MM-1 / BOOT-1 与 C5/C6 窗口 | plan 的三项仍 ACTIVE；tasks 5.x 原出口和 C6 D121 矩阵不能由本轮局部结果代签。C5 apply 未开，新提案是审计修复 backlog。 |
| I02 | 每 boot attempt 单次发现，局部验证后 Discovered | platform.rs:1326 构造局部 bounded inventory，runtime:2087 在成功后一次写 immutable inventory；lib.rs:220 将同一引用送 RAM、hart、device。既有 visible phase 不重解析；host 未执行 pointer runtime。 |
| I03 | 合法 FDT header/block 范围与次序 | :1458 校验 magic/version/offset/alignment/checked block 边界及相交；合法 reservation block 重排内建测试通过。不能把外层合法 free gaps/重排当坏输入。 |
| I04 | 唯一空名 root 与完整结构树 | **P2 准入缺口。** :1361 depth=0 可重新 BEGIN，无 root 生命周期或空名检查；named-root/two-roots 均 Ok。两根分别只含 RAM/hart，错误被跨根合并。 |
| I05 | 唯一末尾 FDT_END 与零 padding | **同准入项。** :1436 在首 END break，未核 declared structure 消耗完；hidden-resource-tail/duplicate-end 及 node/property 非零 padding 全 Ok，隐藏 RAM 不入 ranges。 |
| I06 | reservation-map 自身结构与非重叠 | :1517 checked 16-byte pairs/terminator/非零长度，但未查 map 内部 overlap；overlapping-memreserve Ok，登记两个重叠保留条目。不得因此顺带禁止 map 与节点对同一字节的合法保留。 |
| I07 | profile 有界、溢出与已识别 duplicate | limits/node/range/hart/IRQ/depth/tuple/ranges cells 均 checked push；capacity、duplicate known property、hart/RAM overlap tests通过。预算只计已保存事实，漏节点问题不能由这些绿色测试掩盖。 |
| I08 | 纯拓扑 identity/parent 关系仍保留 | **P2 节点保留缺口。** :1830 Empty early return，根/cpus 等不入 nodes，minimal 有2个 parent ID 无 node；真实 QEMU export 有18个。translated 数值仍正确不等于拓扑关系完整。 |
| I09 | 全 memory node/全部 reg tuples | :1857 对每个 reg push translated range；多 node/range fixture内建测试通过，frames.rs:94 循环全部 enabled ranges。first_enabled_ram 是诊断/旧 allocator 覆盖适配，不是最终账本边界。 |
| I10 | header/node reservation 被 enabled RAM 联集覆盖 | **P2 误拒绝。** :801 要求一个 tuple 全含 reservation；两段相邻2MiB RAM上的跨界 header/node保留区均 ReservationOutsideRam，单tuple对照成功、真实 hole对照正确失败。 |
| I11 | 相邻范围/保留的 allocation accounting | 原 FrameLedger::build:290 合并相邻 RAM；相同4MiB联集和跨界保留区 build Ok，2 frame均reserved、无free。此对照无 legacy reservations，不证明该4MiB配置满足当前 boot minimum。 |
| I12 | bus translation 先于地址事实 | :1757 在child前准备 ranges，:1926 按 ancestor map翻译完整 window；empty ranges identity、missing ranges拒绝、嵌套translation内建 tests通过。未增加新 PCI/nexus 方言。 |
| I13 | phandle/interrupt reference 完整验证 | :768 保留节点phandle duplicate，:843 校验 interrupts/extended parent和cells；正常、有reg未知parent拒绝测试通过。对未保留IRQ-bearing节点本检查根本没机会执行。 |
| I14 | interrupt-bearing 未知节点也需显式分类/拒绝 | **同节点保留项。** classify:1902 不看interrupt属性，IRQ-only无reg节点被跳过；有效/未知parent均Ok且interrupts=0。加reg后分别保留1 IRQ或UnknownInterruptParent，证明是保存门差异。 |
| I15 | status 与 enabled hart exact projection | :1552 按节点 status形成enabled事实；:650 mask checked id/slots/init hart，不截高id。现有projection与duplicate tests通过；仅保留disabled事实不等于该hart online。 |
| I16 | exact MMIO byte window / rounded页独占 | **P2 owner检查缺口。** :814 仅UART/virtio对其他节点Mmio ranges查交；UART在RAM内与只rounded页碰RAM均Ok。其他MMIO同页对照返回MmioIsolationConflict。 |
| I17 | consumer 使用同一份发现事实与一次本地发布 | lib.rs:220 依次adopt同引用；device.rs:4518 在本地构建physical authority后发布。consumer failure会halt，不能从source接线推导所有target消费者已动态执行。 |
| I18 | 全RAM与firmware/legacy reserved进入唯一账本 | frames.rs:88–145 对Ram和两种reserved投影，Mmio忽略，叠加五个原legacy reservations后build。真实纯ledger high frame a0000000可分配/归还且与UART a0001000..a0001100相交；是值域owner冲突证据，未读写该地址。 |
| I19 | 旧region adapter不变成formal权威 | ram.rs:10 检查固定REGION被一段enabledRAM覆盖，仍是pre-C7冻结适配；FINAL-1/C7删除门已有归属。本轮不以旧adapter限制改写D121多range目标或扩大该修复范围。 |
| I20 | hart bring-up和同normal workspace可调度区分 | mp.rs:128保存exact enabled mask，:829 HSM启动该集；formal route/online/stop存在后续owner。host mask tests不证明-smp 1/2/4 online/schedulable矩阵，不重复C2 transport历史证明当C6出口。 |
| I21 | DTB与virtio自描述权威分开 | device.rs:4702只从该transport exact base读magic/id，id0不铸PhysicalDevice；config容量/queue由原设备机制读取。host parser测试未执行volatile self-description，Unknown/MMIO retained不等于已完成Unsupported policy分类。 |
| I22 | Inventory digest与per-resource digest角色分开 | platform.rs:589绑定全部populated nodes/ranges/harts/IRQ；shared:126 owns canonical per-resource digest，排除parser-localNodeId。三项shared和两项inventory digest测试通过；遗漏fact无法因hash正确而恢复。 |
| I23 | generation bind不重解析/更改facts，exact retry | :1017 solewriter/checked sequence/request exact；18tests中的phase、wronghart、字段敏感与idempotency通过。private session:633核common/sequence/correlation，:1323再绑定；同值普通struct不是privatechannel来源。 |
| I24 | Frozen/Failed joint terminal receipt | :1064/:1123验证typed source release/rollback、exact terminal response与receipt digest，preflight后不可失败commit；terminal两项tests通过。private owner:1338以source/aperture/resource floor/resident共同提交，不单独新增第二generation状态机。 |
| I25 | 错配错误不能当可恢复production成功 | pure authority Conflict保持原phase，既有unit允许原exact请求重试；但formal boot_kernel.rs:2196–2248在private dispatch Err后terminal halt，不返回guest继续bind。只证明静态fail-closed接线，不把halt宣称已提交typed Failed receipt；本轮无错误trap运行证明。 |
| I26 | Frozen前普通Device/PM gate | privateowner/device入口消费当前frozen receipt，boot-only source在Discovered窄使用；普通driver grant/M1实际消费已在前审计/后续C5–C7门。局部binding tests不能代签所有operation floor/lease/PM事务。 |
| I27 | QEMU导出/构建/guest运行证据分别记数 | QEMU11.1.1 `virt,dumpdtb`,256M/1hart,-bios none导出5044bytes即退出；内建external test实际读该文件，独立observer也Ok。不是OSboot、签名链、driver/config或hardware allocation与实际消费全集对账。 |
| I28 | C6 D121完整资源矩阵与普通/app/deps目标 | 本轮21个唯一既有host tests+22观察，真实DTB导出1配置。-m边界、-smp1/2/4 schedulability、block容量/LBA、typed用户登录/shell和普通/app/deps仍需实际runtime验收，不能标VERIFIED/M1。 |

## Confirmed findings and limits

四项都是原 owner 内恢复既定语义；不新增资源服务/数据库、兼容fallback或顺带开启C5实施。格式准入的外部依据限于唯一root/末尾END/零padding/map内部非重叠：[DTSpec §5](https://devicetree-specification.readthedocs.io/en/stable/flattened-format.html)、[root命名 §2.2.1](https://devicetree-specification.readthedocs.io/en/stable/devicetree-basics.html)。这不声明当前parser支持所有Devicetree bindings，也不把忽略一般unknown property判为缺陷。

资源集合完整性/拓扑与MMIO owner要求来自本项目D121。正常QEMU输入解析成功，不能排除其他被规范允许的多range配置误拒绝，也不能以绿色测试掩盖malformed fixture被接纳。没有guest、真实MMIO/PTE/CSR、签名链、物理盘或新的boot runtime执行。首次三个Cargo命令、一次QEMU export及23个observer命令各自保留实际输出，观察与tests数量不混算。原foreign34个tracked编辑按字节保留；最终仅提交审计、证据、四项提案及两处精确索引插入。独占Rust cache和observer binary在证据封存后清理，其他agent缓存不动。

证据首轮verify在声明名称对账处RC1：初步agent盘点给错三个shared测试名称，实际源码和测试日志没有改变。原盘点、verifier与错误记录均保全；最终从冻结物理源码提取正确声明，并同时核对21个真实pass名称后通过，未重跑测试或删去失败事实。
