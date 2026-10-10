# 保留 HiveBase G-stage 页表拓扑逐项审计（2026-10-04）

本轮核对 D28/D44/D50、Task H、PT-4 与旧 workspace 的实际 MMU 接点，共16项。确认限定P2：**RAM 的 root[2] 与 MMIO 的 root[0] 指向同一中间表，生成预期 GPA 范围之外的别名**。已先立 [根窗口中间表分离项目](../../legacy-gstage-root-table-separation/proposal.md)，5项实施任务当时未勾选，产品源码当时未改。

旧路径的 A/B fixture 实际调用该映射函数；正式C4由独立 bootstrap/device G-stage 后端承接。本轮没有实际guest访问、硬件翻译或MMIO读写证据，不将旧表错误推断为正式C4启动失败、跨workspace读取成功或M1用户闭环已经完成。

## 输入与实际执行

冻结HEAD `8c867609668790840be63b9ec0410e65992afc91`。29项输入含16项源码/构建输入，全部与HEAD相同；4项未跟踪新提案与3项其他聊天tracked文档编辑分别列明。29项在8条执行命令前后SHA无漂移，observer源码也全程保持同一SHA。

standalone Apple host Rust 1.98.1 通过 `#[path]` 导入**原完整 `crates/hivebase/src/mmu.rs`**，未提取、改写或屏蔽其函数。宿主fixture提供14个context地址常量，逐一与原context字面值核对；提供16KiB/4KiB对齐的root/mid内存，以及读取PTE的walker。它按A/B fixture的原映射调用顺序运行MMU函数，没有执行原lifecycle/allocator、原完整HiveBase crate或原context汇编。

4条exact观察各运行1项/3 filtered，均RC0；前两项断言当前别名错误，后两项核撤销与重建控制，**不是修复PASS**。加版本、编译和2条OpenSpec strict，共8条RC0。MMU模块没有既有 `#[test]` 被运行，本轮原模块tests计数0。dep-info列出observer和原mmu两个本地Rust输入，不声称SDK/stdlib完整依赖闭包。原 `hfence_gvma` 未被调用，也没有Cargo、RV64、CSR/TLB、QEMU、guest或设备执行。

Sv39x4将根表扩为16KiB，保留非根表和原PTE格式，地址按根索引与下一层索引继续遍历；两个根项指向同表时，下一层叶集合会在两个根窗口共享。这是依据官方架构与生成PTE得出的拓扑结论。[RISC-V H extension §14.1.5.1](https://docs.riscv.org/reference/isa/v20260120/priv/hypervisor.html#_guest_physical_address_translation)。本轮walker限定41位GPA，只解码已分配的宿主表和叶值，不读取数字HPA对应的内存。

Atlas返回 `build_mmio_map` 存在，但缓存行号210不同于物理源码231；以冻结源码行号为准，缓存结果不代替原字节。Luna清单记录30个MMU定义、映射顺序、常量、页表组布局及旧/正式接点，采集期源码SHA稳定；它是机械清单，不是额外运行证明。

## 按 task/spec 逐项核对

| ID | 合同与接缝 | 当前实现、判断与验收边界 |
|---|---|---|
| LG01 | 旧D28适配器与formal owner分开；lib:39–62/148、formal_start:6–26 | 非formal start沿旧lifecycle/rotation，formal入口初始化后进入raw generation。模块被声明不代表两套owner相同。本轮未作新RV64链接调用图，不以旧MMU观察代签C4。 |
| LG02 | PT-4整组容量与所有权；alloc:422–490 | 32KiB步长含16KiB root、4KiB mid和12KiB padding；pt_alloc返回base/base+0x4000，64组，pt_free按root回收整组。源码静态核对，没有执行耗尽/释放/复用测试。分离所需表应先核原空余空间，不能新增全局池或减少组数掩盖问题。 |
| LG03 | hgatp使用Sv39x4根；mmu:45–49/64–77 | MODE8/root PPN、root2048项、mid512项；map_range将下一层指针写入GPA根索引，2MiB leaf写入低级索引。原API是unsafe，几何是caller前提；观察使用有效对齐表/范围，不用非法越界调用证明问题。 |
| LG04 | 新建表零化、追加映射保留；mmu:87–101/151–160 | identity/offset均先清root/mid；extend/map_frame不清表。A/B观察沿原构建入口，重建控制实际清旧root[0]/MMIO。没有运行extend/map_frame硬件consumer或新allocator复用。 |
| LG05 | **P2：不同root窗口不能无意共享叶集合**；mmu:68–77/224–232 | RAM root[2]和MMIO root[0]都写同mid地址。A/B观察均读到root[0]==root[2]，低RAM别名和高MMIO别名同时存在。注释的“索引无冲突”只说明写入未覆盖，不能证明每个根窗口只映射自己的范围。 |
| LG06 | A内核恒等映射；lifecycle:180–186 | 原顺序identity→shared→ramdisk→MMIO；host同序得到GPA85000123→HPA85000123。加MMIO前低05000123未映射，加后也指向85000123，flags0xdf。没有执行完整create_kernel_fixture、镜像装载或guest读写。 |
| LG07 | B内核偏移映射；lifecycle:375–387 | 原offset将85000000→87000000，加入MMIO后05000000也→87000000，flags0xdf。B仍指向自己的原HPA；本轮没有证明B访问A的内存或任何跨guest访问。 |
| LG08 | cache与clone只读可执行；mmu:164–177/194–205 | A原cache及低09000000别名均→89000000/flags0xdb；B首块及低别名→8e000000，余块89200000仍恒等。只核原PTE中的R/X无W，不代签VS用户W^X、package身份或cache授权。 |
| LG09 | ramdisk为RW/NX；mmu:183–192/213–221 | A原8a000000及低0a000000→8a000000；B两GPA→8c000000，flags0xd7无X。原A/B的数据HPA差异保持，额外GPA范围仍存在。没有执行blk、filesystem或持久化。 |
| LG10 | MMIO仅在原声明窗口；context:258–259、mmu:231–232 | 原10000000..10200000映射为RW/NX，但90000000也→10000000，同flags0xd7；加MMIO前两处均无映射。本轮仅读取叶值，不读写设备寄存器，不证明所有2MiB物理页有设备或设备总线接受访问。 |
| LG11 | 撤销指定RAM叶与邻叶；mmu:105–117/123–130 | 原unmap_frame清RAM叶，同时其低别名消失；下一RAM叶和MMIO保留。这说明alias共享同一叶，不是独立重复叶或TLB缓存。没有执行hfence，不把PTE清零写成硬件失效确认。 |
| LG12 | 重新建表清旧根与叶；mmu:87–90 | 原A构建→MMIO→再次A构建后，root[0]=0、低RAM/高MMIO别名和旧MMIO叶均消失，预期RAM保留。此为同一宿主内存重建控制，不等于allocator实际分配/回收复用回归。 |
| LG13 | workspace仍使用RAM mid；workspace:617/765/822/902 | 原caller从root+PT_GROUP_MID_OFF派生mid，grow/map/unmap/shrink继续依赖该位置。修复必须核这些接点；既有散帧/连续前缀缺陷由原项目承接，本轮未运行或改动它们。 |
| LG14 | formal G-stage按root index规划；boot_kernel:460–528/1208–1260 | formal plan为root_index找L1，拒绝private/device根冲突，物化按计划页写根；Device使用独立target/backing。仅静态核此分界，没有重跑formal原测试、设备撤销或硬件页表验收。旧中间表别名不扩张成正式backend缺陷。 |
| LG15 | host观察、strict与运行验收分层 | 原MMU真实写宿主PTE，walker与地址常量是fixture；8条RC0含4项观察、2strict和1编译。无原模块tests、Cargo/RV64/QEMU/guest/设备操作；strict只证明OpenSpec结构，不能把错误现状的通过断言称修复。 |
| LG16 | 普通启动与用户闭环仍逐项验收 | profile新旧不一致的P1沿原项目；十一根fresh/restart、M1普通登录/shell/app/deps不由旧fixture的页表观察代签。本项只提出旧owner的最小修正，整体OS审计继续。 |

## 结论、修复边界与证据

原生成表中root[0]/root[2]共享mid，是LG05–LG10同一个原因，合并为一个P2项目。低GPA别名指向原已映射HPA，保留原PTE权限；本轮确认的是额外地址范围，而非额外HPA归属、成功跨workspace访问或实际设备效应。没有为了增加发现数量把每个alias拆成独立问题。

最小修正应让不同root窗口使用原页表组内各自的mid，并同步初始化/回收/派生地址；同一RAM窗口的kernel/cache/ramdisk继续共享。原32KiB组已有12KiB padding是可评估的空间，不因此立新分配器或shadow目录。待实施任务覆盖64组容量、A/B映射/权限、别名消失、RAM map/unmap及表复用，保留其它原项目范围。

[证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-gstage-topology-20261004/manifest.json)保存29输入、完整observer/dep-info/binary、8条命令及原输出、16条scope、Atlas/Luna清单与架构来源说明。源码无漂移；产品Rust/Cargo/lock、原tasks/spec和其他聊天正文不改。出版仅含本报告、新提案、证据和两处精确导航插入。

本轮没有Cargo缓存。standalone binary及dep-info先归档并核SHA，再删除本轮scratch重复编译产物；其他agent目录不动。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-gstage-topology-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-gstage-topology-20261004/verify.py --current
```

verifier只核保存字节与计数，不执行ZIP代码或binary；`--current`只另报输入漂移，不产生新的test/boot证据。全部源码行号来自本轮冻结输入。

## 后续修复追踪

本报告保留原始冻结审计结论。后续在原32KiB页表组内用空余4KiB建立独立MMIO中间表，新建/复用时清空两表；A/B宿主PTE回归确认预期映射保持且上述跨根别名消失。64组分配/释放回归和RV64库构建完成，未运行guest或设备。实施命令、结果和限制见[独立修复证据](../../legacy-gstage-root-table-separation/evidence.md)。
