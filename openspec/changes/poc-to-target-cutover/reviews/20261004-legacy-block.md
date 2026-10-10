# 保留 legacy 块驱动逐项审计（2026-10-04）

基线 `cbe5b8479eaff0503f41aacea255490cef7c2975`。此前 [Block 数据面审计](20261003-block-data-plane.md)覆盖正式 Version2 adapter；本轮补查 `crates/virtio-blk` 的 FS-BLK Version1 库、公开入口、原测试及 `service_blk` 消费链。执行前冻结729个仓库物理输入，包括34项其他工作持有的 tracked 设计修改；原测试、build、metadata 检查和 owned-memory 观察执行前后均与快照一致。实际编译的唯一仓库 dep-info 输入是原 `crates/virtio-blk/src/lib.rs`。工具链、stdlib 和外部 registry 的全部字节未冻结，不声称完整可重现构建环境。

**确认四组 P2 退役债务：safe 裸地址接口、完成关联、发布/回收顺序、失败后状态失效。** 按 [D124](../../../../docs/decisions/D124-modern-virtio-boot-block.md)的冻结决定，归已有 [C6 J3 删除清单](../../c6-m1-cutover-rehearsal/implementation-plan.md)和 [C7 K1 原子切换](../../c7-m1-production-cutover/implementation-plan.md)，不新开旧驱动升级或重复删除项目。下面的路径及断言映射是 J3 的候选输入，**不是已验收的 deletion manifest**；J1/J2、真实 C6 commit、替代运行证据仍须先完成。本轮不改 OS 实现或这些项目的任务勾选。

## 检查方法与结果

原命令 `rustup run stable cargo test --locked --offline -p virtio-blk --lib -- --test-threads=1`，默认 features、专属 target、incremental/debug 关闭，**4个唯一原测试一次通过，0 failed/ignored/filtered**。完整 stdout、冻结 `#[test]`、函数物理行及模块全名逐一对齐；随后的原库 build 单独成功，不计作测试。只读 Luna inventory 提供路径和声明，Root 复核完整驱动源码、实际消费链与外部合同；采用冻结物理行号，不以 Atlas 缓存行号或空查询证明结论。

两份 `#![forbid(unsafe_code)]` consumer 链接原 rlib、仅生成 metadata：任意整数地址调用访问方法、构造后改写公开地址字段，均编译接受。`new` 本身只保存数值、没有解引用，缺口位于后续 safe 访问方法与可变公开字段。**没有执行这两份 consumer 中的函数或非法地址访问。** allocated-memory volatile 仍需满足有效地址和对齐义务，MMIO 特例也有其硬件前提，不能替任意整数赋予有效性。[Rust 官方 volatile 文档](https://doc.rust-lang.org/stable/core/ptr/fn.read_volatile.html)

另一份 observer 持有4KiB对齐的4096-byte DMA 和32768-byte MMIO 模型，所有访问均留在自有 allocation 内；调用未修改的原 rlib，单线程、无设备线程、无真实 MMIO。10条结果包括 fresh version 拒绝、成功初始化控制、三种重新初始化拒绝、正常完成控制、错误 head、异常 used 增量、无提交完成及 primitive 延迟完成。三种 reinit 返回 DeviceError 后仍保留 ready=true/capacity=64；后三个异常完成均返回 Ok(0)。primitive case 先超时、再次 enqueue 后提供前一笔的模型完成，被 reap 接受；它没有调用 transfer/reset，不证明真实设备在队列重置后仍写回旧 DMA。

附加 RV64 lowering 首次因共享工作区的 packager 源码已被实施会话修改，在 preflight 阶段中止，**编译器尚未启动**。随后从原 `inputs.zip` 提取相同 driver bytes，独立降为 `riscv64gc-unknown-none-elf` 汇编，RC0；原测试和 observer 未重跑。可见 enqueue 的 idx store 在 `fence rw,w` 之前，reap 的 `fence r,rw` 在 used.idx load 之前，try_one 的 QueueNotify store 前没有覆盖 I/O successor 的 fence。这是原库编译结果，不是完整 service ELF、guest 或硬件乱序复现。

[VirtIO 1.2 §2.7.13.3.1](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)要求先形成 descriptor/available entry，再以适当屏障发布 idx。[RISC-V 官方 Memory/I/O 说明](https://docs.riscv.org/reference/isa/v20260120/unpriv/mm-eplan.html)要求内存写到 I/O 写的顺序由覆盖两类访问的 fence 表达。另一方面，VirtIO 的 legacy used-length 约定允许驱动忽略历史不可靠的 len；本轮所有完成模型的 len=0，**未将 len 未校验列为 legacy 缺陷**。正式 D124 的严格长度合同只适用于其替代路径。

## 逐项核对

`drv` 指 `crates/virtio-blk/src/lib.rs`，`svc` 指 `crates/sos-services/src/bin/service_blk.rs`，`modern` 指 `crates/system-services/src/bin/block-driver.rs`。下列行号对应执行前冻结输入。

| ID | task/spec 合同 | 实现、结论与证据界限 |
|---|---|---|
| LB01 | FS-BLK 与 D124 正式驱动分期 | drv:1–10、README 与 D124:14–16明确 Version1/QueuePFN 旧机制；此前24项 Block 审计不能覆盖本轮入口。保留机制不成为 BootGeneration、formal Device 或普通应用启动证据。 |
| LB02 | 退役持有者与完成前置 | D124:270–274、plan 的 D124 与 FINAL-1、C6 J3/C7 K1 已持有冻结和删除。四组确认项进入候选清单；不新增兼容层，不提前删除库，也不把旧驱动升级加入 C5 登录/shell 前置。 |
| LB03 | 状态的真实存放位置 | drv:109–145无 static，状态由 svc:348–360写入原 W-block；svc:514–518私有 getter 返回固定 VA 的 mut 状态。实际单线程使用前提属于旧服务生命周期，不能替公开库的一切 safe 调用建立映射前提。 |
| LB04 | safe 地址访问必须有 Rust 前提 | drv:149–183、233–282、345–367从整数形成 volatile 指针。safe 地址 consumer 编译接受，确认 LEGBLK-1；没有非法访存执行、没有 kernel 授权绕过观察。new 和返回整数的 bounce_va 本身不因未解引用被误报。 |
| LB05 | 后续访问的映射寿命不能任意改写 | drv:112–119公开地址/ready字段可在构造后 safe 修改；第二份 metadata consumer接受。仅让构造器承担一次地址检查不能保证随后状态，仍归 LEGBLK-1，正式路径由实际 Device/DMA owner 承担。 |
| LB06 | 原8槽扫描与 Version1 拒绝 | drv:154–184只匹配 magic/DeviceID=2并拒非1；fresh Version2 模型得到 DeviceError、ready=false/capacity=0。不是 DTB 发现，也不替代正式资源准入或 modern feature negotiation。 |
| LB07 | init 拒绝后不得留下可用旧状态 | drv:155、175–195的早返回未清 ready/capacity；三条已成功 init 后的 version/queue/scan 拒绝均保留 true/64，与 capacity 的“失败=0”说明冲突，确认 LEGBLK-4。svc ensure 已 ready 时直接返回，未观察生产 reinit 可达，更未认定当前 guest 用旧 capacity 成功读盘。 |
| LB08 | 原队列布局保持完整有界 | drv:28–49、86–98、214–228布局静态约束与原 layout test 通过；queue num16、align4、PFN值来自旧合同。不能用正式8-entry或 modern 布局反向要求 legacy；public 裸映射大小/对齐义务归 LB04。 |
| LB09 | 原 IN/OUT 三段链方向 | drv:233–257的 hdr16/data512/status1，IN 数据为设备写、OUT 数据为设备读；两项原 descriptor tests通过。GPA identity、实际 DMA 与 raw-store 数据完整性未在 host 模型执行。 |
| LB10 | entry→idx 发布点 | drv:259–266在 idx 后才 Release；源和原库 RV64 汇编一致，确认 LEGBLK-3的发布缺口。设备可在观察 idx 后访问链，尾部屏障不能补此前发布顺序；没有乱序硬件结果。 |
| LB11 | idx→QueueNotify 需覆盖 Memory/I/O | drv:269–270、321–325只 volatile 通知；RV64 try_one 为 idx store→fence rw,w→MMIO store，没有 I/O successor。仍归 LEGBLK-3；现代 adapter 的同类缺口已有 block-dma-mmio-ordering-integrity，未合并成旧驱动修复。 |
| LB12 | used.idx→status 的回收顺序 | drv:274–283把 Acquire放在首次 poll之前，之后 status load 没有接收屏障；RV64同样 fence 在轮询外。同归 LEGBLK-3，owned 单线程模型只证明值路径，不能验证设备可见顺序。 |
| LB13 | 完成关联到实际提交的 head | drv:278–283只看 idx变化并读 status、不读 used id；正常 head0对照和错误 u32::MAX head均 Ok(0)，确认 LEGBLK-2。正式 core 的 exact-head 验证是候选替代，尚不代表本轮完成 guest 验收。 |
| LB14 | 完成增量与 pending request 关联 | 同段对任意不同 idx更新used_seen，没有 pending提交事实；一个 enqueue 的 idx2、完全未 enqueue 的 idx1均 Ok(0)，同归 LEGBLK-2。旧单笔 transfer 合同不支持把异常跳跃解释成两笔合法完成。 |
| LB15 | legacy used length 的正确分期 | drv不读 used len；原 reap test也只写 idx/status。按 legacy 长度例外，本轮不将此行为判为缺陷。modern:632–650严格 delta/head/length/status属于 D124新合同，不能反向替代旧合同判断。 |
| LB16 | poll 超时与迟到完成 | drv:284–288有界轮询耗尽返回 IoError；原 reap test含先timeout后完成。额外 primitive 两次 enqueue 模型再次得到 Ok(0)，说明公开低层方法没有请求代际关联；未观察 transfer 的真实reset/超时 DMA custody，不扩大确认项。 |
| LB17 | reset 与 GPA偏移猜测属于旧旁路 | drv:292–318以PFN0重装，忽略setup结果，首次任何错误后 wrapping_add固定0x02000000并重试。按 D124退役，不提升为正式 DMA mapping/epoch/quiescence设计，不声称本轮执行了这一重试或错误设备写。 |
| LB18 | 生产读写服务的边界 | svc:362–389 ready短路/GPA0拒绝；392–495先校验capacity和旧W-block范围，读transfer后copy、写copy后transfer；错误映为旧InvalidArg。capacity来自device config，不把RAM盘的65536打印误报为disk1固定容量。没有新 IPC、服务或QEMU执行。 |
| LB19 | 原断言到替代验收的逐项映射 | 4个原测试分别映到modern queue placement、Read/Write/Flush descriptor和exact completion纯机制。outer ticket/used delta/IRQ/reset与真实 I/O仍需C6实证；legacy配置日志、原run.sh loader不得充当正式替代证据。详见candidate-retirement.json。 |
| LB20 | 输入、并行改动与交付边界 | 执行时729输入均一致；后续实施会话修改的 CLI/argv/shell源码与tasks单独记录为并行变化，未冒充本轮输入或修复结果。冻结证据验证与当前工作区对照分开；导航只加入本轮条目，implementation/C5/C6/C7任务与其他工作字节保留。 |

## 已有 OpenSpec 的候选退役输入

| 确认项 | exact 旧路径/符号 | 已有持有者与替代方向 |
|---|---|---|
| LEGBLK-1 / P2 | `crates/virtio-blk/src/lib.rs` 的公开 raw-address 字段及 init/enqueue/kick/reap/transfer | C6 J3 → C7 K1删除旧crate及消费链；正式 Device/DMA authority adapter 的 Rust前提需独立检查。不是增加一个 public registry、wrapper或兼容 handle。 |
| LEGBLK-2 / P2 | 同文件 `reap` 及公开 enqueue/reap组合 | 同一退役链；formal core的completion合同和outer ticket/epoch/IRQ/reset由真实consumer门验收。 |
| LEGBLK-3 / P2 | 同文件 `enqueue`、`kick`、`reap`、`try_one` | 同一退役链；替代路径先关闭已有 [VU block顺序项目](../../block-dma-mmio-ordering-integrity/proposal.md)。本轮未修改现代adapter，也未认定该项目已经完成。 |
| LEGBLK-4 / P2 | 同文件 `init_nth` 与公开 ready/capacity | 同一退役链；modern activation/rejection/geometry与服务生命周期需替代证据。模型reinit证据只限定旧API行为。 |

候选依赖还包括 `crates/sos-services/Cargo.toml` 的 `virtio-blk` dependency、`service_blk.rs` 的 virtio_boot/ensure_virtio/virtio_drv/read/write，以及 `crates/boot/run.sh` 的旧驱动build/loader/assertion入口。清单列消费关系和断言范围，**不要求删除整个 run.sh 或所有旧测试**；最终每条保留、迁移、新合同取代或删除须由 J3 按完整替代证据决定。

## 交付与复验

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-block-20261004/manifest.json)保存冻结输入、原命令stdout/stderr、4项census、10条观察、两份metadata consumer、原库RV64汇编、首次preflight中止说明、候选退役映射、严格验证及独占缓存清理记录。只读验证：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-block-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-block-20261004/verify.py --current
```

默认验证冻结证据；`--current`另报未纳入本轮的工作区变化，不把旧执行记录改写成当前构建通过。四项待处理债务已归现有OpenSpec，不修改实现，不提前验收C6/C7。登录、shell、普通应用及 `/app`/`/deps` 主链仍由既有C5项目继续完成。
