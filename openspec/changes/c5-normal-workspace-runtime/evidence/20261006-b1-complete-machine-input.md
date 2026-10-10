# B1 完整机器输入分型与 source 投影

## 范围

本片交付原 B1 2.2 的数据前置：在唯一 `MachineGenerationManifest` 内区分原单 kernel 与 M1，绑定两侧 placement 和既有 topology v3，接通 approved source encoder 的同源投影，并让旧消费者明确拒绝 M1。**B1 2.2/2.3/2.5 不勾选**。合成九/四根 host fixture 不是真实 machine provisioning；实际 artifact orchestration、九 raw caller grants、两 kernel 局部 adapter、HiveBase/SoS 私有 handoff、资源与 guest 继续开放。

产品基线为 `2863fad1d57cfa395db0a3456d3161ce34be7597`；验证期间 reviewer 的 docs-only 提交 `00fdb458` 不改变产品输入。原 [D125](../../../../docs/decisions/D125-machine-generation-manifest.md) 与 [source §1.2](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#12-完整-m1-machine-generation-preimage) 同步固定本片合同。

## 实现

- 原 Manifest 的 private profile 分支持有单 root-set，或既有 M1 topology 与 normal placement；SYSTEM placement 复用原字段。topology 仍是两侧 root/kernel pair/raw bindings 的唯一 holder，没有新增平行 Manifest、摘要算法或 source DTO。
- 原 `new` 的 v5 preimage 顺序不变；`new_m1` 使用 `SOS.boot-machine-policy.v6\0` 和 `u8 tag=2`。两 VM placement 顺序、共同资源/槽/密钥/provenance、唯一 topology digest 与 CatalogBinding 进入完整摘要。后置完整 Manifest 不反向进入两个 SoS 的 ELF 编译输入。
- M1 槽上限使用 checked `4096 + MAX_M1_BOOT_SOURCE_BYTES`，最少容纳 slot header 与 source header；原单 bundle 上限仍约束原单 kernel 分支。每个 VM 的 GPA 几何独立，允许跨 VM 重叠；SYSTEM aperture 只与 SYSTEM placement 检查，实际 HPA/owner 排他仍由原物化准入负责。
- 既有 `M1BootSourcePolicy::from_manifest` 验证同一个 Manifest 并取得 topology、workspace IDs 与槽容量。`encode_approved_m1_boot_source` 硬切为该输入，保留真实 supplied ELF 的 pair 重建和整份 local bundle/root/object 对账。该数据 API 不授签名、I/O、启动或 grant 权。
- 旧 root/placement getters 对 M1 返回 `None`。旧 BootMachinePolicy 在设备激活/受保护 I/O 前拒绝，private handoff 在 slot/finalize 前拒绝，raw writer 在 catalog staging/读密钥/创建输出前拒绝；原 formal entry 与 C3/C4 assembly/profile 消费者沿既有错误路径处理。

## 验证与实际工件

命令、原始日志、输入指纹、差异和实际 ELF 见[同名归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-complete-machine-input.tar.xz)。

| 门 | 实际结果 |
|---|---|
| 首轮 shared 默认 / boot-handoff | 230 / 273 passed，RC=0 |
| packaging library / 完整 integration 与 doc tests | library 152 passed、10 ignored；完整命令 RC=0 |
| macOS 直接 HiveBase host test | RC=101；`sbi-rt` 使用 RV64 寄存器，43 项目标不适用错误；保留日志，不算通过 |
| 首轮原 formal | RC=1，止于实际十一 ELF 生产生成画像与 checked source 字节不等；尚未到 SoS/HS 栈证明 |
| 仅派生画像修正后的完整原 formal | 3694 Rust tests passed、10 ignored；RV64/实际 ELF/profile 与原预算门通过，最终债务门 RC=1 |
| SoS bootstrap / HS 栈 | 63632/65536、123568/131072 bytes |
| 当前 C4 runtime 的 51 ROOT | 最大 424784/507904 bytes；原 16384 reserve 与 524288 stack 未改 |
| 十一 native roots 栈 | 最大 115552/131072 bytes |
| 债务 default / details | 均 RC=1；PID 808/800、裸 HPA/GPA 626/610，fixed_megapage 235/236 |

独立 v6 preimage 测试逐字段拼完整 bytes，覆盖明确分类、两侧 placement、两侧 revision、九 binding 各自 domain/mask 变异、跨 VM 地址重叠与 SYSTEM aperture 冲突。槽测试覆盖最小、超过旧单 bundle 上限但合法、最大 block-fit、超限、不等长及乘法溢出。原 source 双序号、错 ELF/revision/index、交换 bundle、容量拒绝保留；旧 writer 的 M1 反例先返回 `InvalidManifest`，坏 geometry/空 bundle/坏 catalog/缺 key 不会创建 staging/output。

画像修正只复制实际生产生成器 stdout，原 1043 行中仅 16 行派生 digest 改变：RawStore、Identity、Credential、Assembler 各 plan/context/package 三项；Package 另有 image 一项，共四项。283 字段及整文件剩余 bytes 全等，未改角色、依赖、内存、初始 grants、Ready、placement、密钥或 catalog 事实。原/新完整 profile、实际十一 ELF、原 argv/RC 与逐字段/全字节证明均保全；不据此推断漂移原因。修正后重跑原 formal 的生成画像与 checked source 全等，十一输入 ELF 与首轮逐一相同。

首轮临时目录 watcher 只捕获到零字节生成输出，收据明确保留这一缺口；它不作为画像成功证据。随后用同一原 argv、实际 ELF 与公开 formal test-only provenance seed 独立重生成；临时 key 删除且未归档。第二轮保留 110 项非密钥工件快照及完整日志，实际十五 ELF 单独保全。归档不含 DER/PEM 或 raw 镜像。

两轮各有 660 tracked 仓库构建输入冻结；第二轮前仅必要的 checked profile 改变，最终 660 项 bytes/mode/SHA-256 与第二轮前一致。外部工具链与锁定依赖以原命令合同/版本识别，不冒充其源码已由仓库冻结。旧 v5 **算法**不变不能推断新 ELF 或当前画像摘要不变。原债务规则与 baseline 未改；新增两条 GPA 几何说明仍由原 raw 规则计数，不在此片扩展 classifier。

未运行签名 raw authoring、QEMU、重启或新 M1 runtime；原 formal 在债务门停止，不能把此前的 host/ELF 结果写成全门通过。

## 磁盘

本轮独占 `/tmp/scriptos-m1-machine-manifest-target-20261006`。构建与 watcher 结束、实际 ELF/日志保全后已删除 5035 个文件、2544268180 bytes（2504792 KiB 分配）；未动共享或 reviewer target。证据压缩归档读回后，再删除本轮证据的临时重复副本。

归档 9691248 bytes，SHA-256 `02e5410a219e8251ac3b0e9719fab348ff4a710dabc9ef54ab10f1e4305cec54`；254 个成员，253 项清单逐项读回验证。270 个本地引用目标存在，scoped rustfmt（生成画像保留生产字节）、两 change OpenSpec strict 与 diff check 均通过。

## 归档元数据更正（2026-10-06 独立审阅）

原归档 `build-inputs-final-before.json` 中 checked profile 的 `equal_baseline=true` 错误：记录的新 SHA-256 为 `890b2b09…358b5d`，baseline 为 `507c2877…85f9`，正确值是 `false`。两次 final 输入冻结相等与最终 Git 回读结论不受影响。原归档保留不改；[更正收据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-complete-machine-input-correction.json) 固定原归档/member 哈希、原字段及独立比较结果。
