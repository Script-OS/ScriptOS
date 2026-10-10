# 纯布局机制与 boot/MM 消费边界逐项审计（2026-10-04）

基线 `1ae1500b9015dd862d7fefba3e7d0438afe86902`。本轮补查此前 MM core/runtime 报告未展开的 `crates/layout-core`：完整846行原源码、全部公开声明、9项原测试，以及 kernel genesis sealer 和 SYSTEM MM 的静态消费边界。执行前冻结716个仓库物理输入，其中38项为其他工作持有的 tracked 修改；8个实际命令执行前后，这716项均无漂移。后续实施变化另外记录，不把历史执行结果扩写成当前工作区或完整 OS 的验收。

**18项合同核对未确认新的实现缺陷，不新增修复项目，也不修改 OS 实现或任务勾选。** 这里的 registry 是调用方拥有的数值容器，布局结果不是映射权限；release 不是撤销回执；quality 是调用方声明的标记。保留这些边界符合既有架构，不为纯机制增加 AddressSpace、熵审批或另一份运行期账本。

## 方法与结果

原命令 `rustup run stable cargo test --locked --offline -p layout-core --lib -- --test-threads=1`，默认 features、独占 target、incremental/debug 关闭：**9个唯一原测试一次通过，0 failed/ignored/filtered**。后续原库 build 单独成功；Cargo metadata、工具链版本、observer 编译和执行分别计数，不冒充原测试。dep-info 显示实际编译的仓库输入只有原 `crates/layout-core/src/lib.rs`；外部 BLAKE3、stdlib 和工具链全部字节未冻结，不声称完整可重现构建环境。

`#![forbid(unsafe_code)]` observer 链接未修改的原 rlib，执行纯数值输入，保存23条原始观察：12条 malformed range 拒绝、两个 Sv39 canonical 半区 exact fit、零容量、guard-only 重叠、相邻边界、容量失败、重复 release、候选耗尽，以及 entropy 输入形状、域分离 fixture 和采样边界的聚合观察。失败观察均检查 registry 原内容未变。23条是 stdout 观察，**不是23项新增测试**。没有指针、PTE、MMIO、guest、硬件地址访问或服务执行。

Sv39 的 bits 63–39 必须等于 bit 38 的符号扩展；本轮核对窗口首字节和末字节，以及是否跨越两个 canonical 半区。高半区数值机制接受不等于允许用户映射，用户窗口批准仍由调用方承担。[RISC-V 官方 Sv39 说明](https://riscv.github.io/riscv-unified-db/manual/html/isa/isa_20240411/chapters/supervisor.html)

## 逐项核对

下列物理行来自执行前快照。`core`=`crates/layout-core/src/lib.rs`，`boot`=`crates/sos-kernel/src/boot_layout.rs`，`mm`=`crates/system-services/src/mm_registry.rs`，`anon`=`crates/system-services/src/mm_registry_anonymous.rs`，`wire`=`crates/shared/src/boot_memory_import.rs`。合同以冻结的 memory-service 架构文档及 umbrella plan 为准。

| ID | task/spec 合同 | 实现、结论与证据界限 |
|---|---|---|
| LY01 | 纯算法与 MM 权威分离 | memory-service:671–680、plan:4755–4769；core:1–10/137–141明确无 AddressSpace、MappingRecord、charge、PTE、receipt 或 seal。全部29项公开声明是数值机制，无需加另一份权威实体。 |
| LY02 | 4KiB granule 与完整输入形状 | core:295–319拒零/非页倍数size、非页对齐guard/window、反向或空window；12条 observer malformed cases和原 malformed/overflow test均通过。算法验证不替代 assembler 的 region/policy 准入。 |
| LY03 | 声明对齐不得缩成页对齐 | core:306–308要求 alignment≥PAGE且power-of-two；321–335向上/向下求合法候选端点。原 declared_alignment test含更大对齐和拒绝项；没有将大对齐 silently 放宽。 |
| LY04 | Sv39 hole 与跨半区拒绝 | core:315–317/403–410校验start、end−1及bit38半区一致；原 exact-fit test与observer hole/cross-halves拒绝通过。窗口end是exclusive，低半区最后一页exact fit合法；没有实际walker fault测试。 |
| LY05 | guard、size 与端点算术不溢出 | core:321–334 checked add/sub和对齐round-up；原 overflow test及observer guard overflow/excess拒绝通过。合法候选 start 位于界内，后续私有record getters的add/sub因此有前提；safe调用方不能直接写入非法字段。 |
| LY06 | 含guard的半开区间重叠 | core:63–73及194–201对完整reserved span做对称区间交；原 spanning/guard-only test和observer guard-only拒绝通过，两个区间仅边界相接可共存。算法只保留guard数值，不负责实际PTE留空。 |
| LY07 | exact import 需同时满足窗口与对齐 | core:169–210先求bounds、核exact start，再拒重叠并找空槽；原 exact import alignment/window和overlap tests通过。已认证boot snapshot由MM承担，这个函数不会认证一个caller自称的import。 |
| LY08 | 有限容量与拒绝无registry副作用 | core:203–209/255–259只在空槽存在且合法候选成立后写入；observer N=0、full registry拒绝通过。malformed/overlap/capacity失败保留entries/count。错误分类的先后次序属于现有API，不承诺失败时RNG回滚。 |
| LY09 | exact remove与槽复用不授予撤销权 | core:216–230按完整PlacedRegion值查找；原hole-slot复用及observer重复release拒绝通过。Copy几何值不带AS/generation或ABA防护，MM必须先核reservation和consumer terminal；这与memory-service:679–680一致，不能当成纯core缺陷。 |
| LY10 | placement候选有限且不放宽约束 | core:260–284 checked候选数量，最多256次候选碰撞后返回PlacementExhausted；observer填满唯一候选window后拒绝且registry不变。不保证有空洞必能找到，也未把随机碰撞失败误报为容量失败。 |
| LY11 | 候选地址乘加保持在合法界内 | core:260–273：sample<slots且slots由(first,last,alignment)形成，所以slot×alignment≤last−first，start≤last；同canonical半区window限制完整guard。该算术结论来自源码边界，不声称穷举全部u64输入。 |
| LY12 | counter流有显式耗尽结果 | core:81–104私有counter以checked_add递增，溢出前返回None而不wrap；BLAKE3 keyed domain与LE counter产生u64。u64::MAX边界只做源码推理，未改私有字段或运行2^64次。 |
| LY13 | 有界采样不能等同固定hash次数 | core:109–123拒upper=0，以可整除upper的zone作rejection sampling；observer6个upper各32次全部落界。192样本不是均匀性/不可预测性统计证明；256是placement尝试数，sample_below内部可能多次draw，不宣称最多256次hash。 |
| LY14 | deterministic流明确quality=0 | core:351–361从公开seed派生固定流，rng():398–399重开相同stream；原same-seed/address-space test通过。该变化只供reproducibility/degraded使用，不是ASLR证明；boot实际持有一份mutable stream跨group消费。 |
| LY15 | approved key形状、域与quality由caller负责 | core:365–395拒quality/key/AS/layout generation的零形状，以AS和layout generation域分离；原entropy test和observer4形状拒绝通过。公共fixture quality=1337原样保存符合caller-owned marker合同，不能证明source获批或receipt有效；不同AS只观察一组fixture。 |
| LY16 | genesis sealer是有界私有消费者 | boot:268–310核exact source/domain；322–355保存group最大alignment，360–408调用同registry后核每member最终alignment/span，412–449处理SP padding/import window。517–585把Approved与显式Degraded分支分开，approved失败不默默降级。这里只读接线，未重跑BootWired、stack seal或启动guest。 |
| LY17 | MM import、runtime placement和release仍保留外层身份 | mm:331–418保存root/AS/layout generation并exact导入；893–935与1060–1117将region连同私有requester/request/reservation/quality0/full digest保存；1541–1555按AS/layout找原registry后release。anon:1134–1159额外绑定匿名请求字段。外层身份/事务原有完整审计仍适用，本轮未重新验收这些host测试或MemoryControl操作。 |
| LY18 | 异常观察与证据等级必须闭合 | mm Device/Bulk摘要未直接写workspace_generation，但正式c4路径1470–1475先核caller与import policy一致，wire:138/364–369/538–563将policy字段纳入已校验transfer digest，而mm:1598/1633又绑定该digest；未确认独立漏绑定缺陷。无c4 feature的旧host fixture不替代正式准入。716项历史输入、9项tests、23条观察与当前漂移分别保全，不代签5.7或C5登录/shell/app/deps。 |

## 交付与边界

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/layout-core-20261004/manifest.json)保存716项冻结输入、9项物理行census、全部原stdout/stderr、observer源码与23条观察、dep-info记录、静态source slices、严格OpenSpec验证和独占缓存清理记录。首次runner准备时错误地假设可选 `rust-toolchain.toml` 存在，因FileNotFoundError在启动任何compiler/test前中止；原runner和说明保留，纠正后原测试仅执行一次。这是审计脚本准备错误，没有记作OS测试失败。失败的部分归档只保留尺寸/hash记录，未冒充完整快照。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/layout-core-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/layout-core-20261004/verify.py --current
```

默认命令只验证已归档的冻结证据；`--current`另列工作区输入漂移并核本轮core/静态接线范围，不会编译或执行Rust。其他工作持有的修改和staged entries原样保留。本轮没有新OpenSpec修复项，完整OS审计继续；普通用户登录、shell、应用和 `/app`/`/deps` 的端到端验收仍需既有C5实现及guest证据。
