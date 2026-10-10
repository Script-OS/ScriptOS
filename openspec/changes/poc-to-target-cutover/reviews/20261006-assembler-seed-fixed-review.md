# Assembler preparation 依赖迁移固定提交复验

本轮按原 [B1 tasks 2.2/2.3/2.5](../../c5-normal-workspace-runtime/tasks.md)、[F1/F2 与 BP3 的实施边界](../../c5-normal-workspace-runtime/implementation-plan.md)及 [D139 运行组成](../../../../docs/architecture/lifecycle/m1-runtime-composition.md)审计固定提交 `c09667665c3a96728cdaf63ba262bb2e12dabfd5`，父提交为上轮审计 `3edd9b6a3b120e34bc5896c82477b1af6552828d`。**移除 Assembler pre-Ready Identity 依赖的 preparation 局部闭包可以签收；M1 实际九/四根启动、普通 launch、登录、shell、`/app` 与 `/deps` 仍未交付。** 不将当前 C4 十一根启动证据解释为 M1 完成。

固定提交包含25个产品/合同路径及5个 OpenSpec 投影/实现证据路径；产品集合含删除两份 Assembler Identity helper。Root 本轮只发布审计与证据，没有修改 Rust、checked profile、classifier 或 baseline。

## 按原 task/spec 核对

| 原项与合同 | 固定实现及核对 | 签收范围 |
|---|---|---|
| B1 2.2/2.3、D139 §2：seed 的启动依赖 | Assembler `StartAfter` 从 Package/Identity 改为 Package/raw，mask 从384变为160；flattened dependency 尾部为5、7。preparation 删除 Identity `DescribeRecovery`，保留 raw session/Head 恢复及独立 Package 当前 catalog 验证 | 此依赖迁移通过；当前 guest 中 Identity 仍先 Ready，未证明 Identity 未就绪时的 M1 隔离 |
| B1 2.2：实际初始 grants、artifact 与 ELF | 同一 owner 硬切五 handles：self=0、clock=1、Package=2、raw=3、MM=4；两 bulk profiles 为 catalog 两页、raw 一页。grant revision=7，Ready domain=v7，依赖 roles 为11/8/6；实际 artifact、linker 标记、machine profile、kernel route 同步 | host 合同、拒绝语料及保存实际 Assembler ELF 严格检查通过；这五 handles 尚不包含完整 M1 seed 所需本地 LaunchAuthority/PM |
| B1 2.3：旧权限拒绝边界 | 仅删除 Assembler→Identity 路由和 operation；canonical C4 service operation 数由23变为22，显式拒绝 Assembler `DescribeRecovery`。Credential→Identity 仍保留 | feature 启用后的六项 kernel route 测试通过；没有扩大 Credential 或其他 caller 权限 |
| B1 2.3、D90：MM 窗口与临时 heap | 两窗口请求使用 request IDs 1、2；terminal take 后先 Close，成功关闭后才接受 exact GVA/length。后续 `AnonymousMemory` 的初始 last_request=2，因此下次 request=3。Entry 在 Ready 前 dealloc/decommit、完成 pending、release 并核 `is_released` | 三项窗口测试及固定源码顺序通过；原 heap/D90 owner 未改，不冒充整套故障生命周期验收 |
| B1 preparation 与 [record v1](../../../../docs/interfaces/storage-formats/bootstrap-preparation-record-v1.0.md) | raw recovery → current Package Describe/ReadCatalog → exact forest/action/node/revision 核对 → encode 原 v1 record → persist。原 Identity 调用返回值本就未参与 record；record 不新增 User/membership/Identity observation/BootGeneration | 五项 preparation 测试通过；实际 guest 保存396B record，完整 CatalogBinding 和 catalog body 与独立签名输入匹配 |
| preparation Head 的单 writer/提交点 | `persist_with` 保留 record/store/session 验证，重新读取 Head 并要求与原 expected Head 完全相同；ObjectPut 后 CAS 仍使用原 expected ID/sequence，unknown 效果停当前路径 | 原 raw owner 和 CAS 语义保留；静态顺序不代替全部 raw 故障/同盘恢复测试 |
| B1 2.2/2.3：真实 machine producer、两个 kernel 与 handoff | 当前实际 ELF/profile/raw/guest 仍为 C4 十一根；本片没有接入真实 M1 九/四根 orchestration、九 raw caller grants、两 ELF local adapter 或 source lease/private handoff | 原任务保持开放 |
| B1 2.5：seed failure consumer | 未交付受批准分类驱动的 kernel health/readiness、PM 已认证目标终态、合法 Wait/Close 与原 D90 联合回收 | 保持开放；不能用健康 C4 guest 代签 |
| F1/F2/BP3、D139 §2.3/§9：普通 launch | 当前 Entry 在 preparation、heap 释放和 Ready 后仍 sleep；尚无 immutable Assembly/exact target、SYSTEM scoped authority、User admission、MM Prepared、namespace/env/stdio 和 StartCommit consumer | 按原任务继续；没有复制 change 或提前勾选登录、shell、应用路径 |

固定字节回读确认 `assembler_raw.rs`、`assembler_catalog.rs`、`bootstrap_heap.rs`、`boot_invocation.rs`、`runtime-native/src/memory.rs`、`shared/bootstrap_preparation.rs` 与父提交相同。`assembler_preparation.rs` 仅改说明文字，record codec 没有改版。删除 pre-Ready 调用没有引入第二个 preparation/AssemblyHead owner。

有一处确定的合同投影遗漏：固定 c096 的 [M1 source §3.1 MM client 表](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#31-qemu-本地-mm-合同)仍把 Assembler slot 写为5，实际 shared 两侧 typed 表和现有测试已使用4。实现方以仅含两个文档路径的 `fd64aec8e0e5654efd5bb823b7ccae3b2fa2c916` 将该字段改为4，并在原 B1 evidence追加说明；Root 核对精确 diff、原实现/测试常数及产品树无变化。此项在原任务中修正文档，不另建产品 owner/change，不改历史归档，也不为一个数字修正重复 Cargo/guest。

## 固定输入与独立执行

Root 最初保存不可变 WIP 静态快照：420个已跟踪 Rust 路径、418份现存 Rust 和31份选定 baseline。固定提交后，418份现存 Rust 以及全部25个产品/合同改动逐项与 Git 字节相同；后续更新的 OpenSpec 投影不声称与早期快照相同。inventory 中40条候选 occurrence 和120行上下文均回读；六个旧 Identity helper/slot/profile/op 标识为零 lexical hits。候选包含声明，不能称为40次调用；31份选定 baseline 也不能与全量418份 current 的计数作整体差分。

peer formal 的645条 final input rows 前后完全一致，其中643条 live 输入和两个 deleted tombstones。Root 从固定 Git 提取同一643份输入，核 blob、长度、SHA、mode，独立执行前后均无 overlay 或字节变化；两个 helper 在固定 Git 中确实缺席。这是声明的仓库输入集合，不包含外部 registry/toolchain 的完整字节闭包。

| Root host 执行 | 结果 |
|---|---|
| shared `assembler_boot` | 2 passed，RC=0 |
| shared M1 MM/Assembler local contract | 1 passed，RC=0 |
| system-services preparation | 5 passed，RC=0 |
| system-services 两窗口取得 | 3 passed，RC=0 |
| packaging Assembler artifact/grant 拒绝门 | 6 passed、1 ignored，RC=0 |
| SoS `c4-memory-import` service routes | 6 passed，RC=0 |
| 保存实际 Assembler ELF 的 exact ignored test | 1 passed，RC=0 |

七个有效命令累计24次 passed、0 failed；artifact 组默认忽略的实际 ELF 测试随后以 `--ignored --exact` 单独执行通过。Root 初次 route 命令漏开已有 `c4-memory-import` feature，RC=0但实际0 tests，被 runner 的非零测试断言拒绝；记录保留，修正后仅补跑未验证范围，前五组没有重复执行。此为 Root 验证命令错误，不是产品回归。

工具版本、argv、环境、每项 test 名称、stdout/stderr、原始失败读取记录、固定来源和实际 ELF 在[Root 证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/assembler-seed-fixed-20261006.tar.gz)中，索引为[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/assembler-seed-fixed-20261006-manifest.json)。Root 使用独占 Cargo 目录，保存实际15份 ELF并执行严格 Assembler artifact 检查；没有新 RV64 构建、生产签名 raw 或新 QEMU 运行，也没有读取受保护 boot 私钥。

## 实际工件、guest 与总门

实现方使用原 native profile 生成段得到139946B checked/generated 文件，二者逐字节相同，SHA `dd41cdd80eebfb57fd565805230e857ace0dcf338720c26fd4e090962c9395ae`。旧 profile 为140799B、SHA `890b2b09bd70faf0000bee34034c244d5d6548b89a5ab8ceea574c2c1a358b5d`。Root 回读完整差异：非 Assembler roots 仅 plan/context/package 摘要变化，其中 indices 1/7/8 另有 image 摘要变化；Assembler 另有 dependency、grant revision、handle count/plan、Ready 与窗口/数组结构变化。没有把实际工件摘要漂移归因于未证明的编译原因，也没有把非 Assembler grants/预算解释为被修改。

原 standalone signed raw authoring 与 kernel root 语义核对 RC=0，实际 raw 为100663296B、SHA `dded903fbc4efe3af6a59f1bfd05c4b6f60b6948d2b48f071d3e64d2eb6f70bf`。归档只保留四份 raw 指纹，没有 raw 盘或私钥。新 guest 使用实际交付的 SoS ELF `0d02620925584a85764d899619b52550395a7c74b959e3e7e9841dc42d0edea8`，观察窗口采用保存实际 Assembler ELF `8c4ad5b173beb06de7b5c0174c400deb5d774cb54aff0ad62c1f5766ad6c1423` 的 prepare 调用/返回地址 `0x224e/0x2252`、entry `0x2568`，并按该实际 Rust ABI 从 a6 取得 destination。debug ELF 仅供 GDB types；它与 guest ELF 的11个 SHF_ALLOC sections相同，但完整文件不同，不能声称两 ELF 全字节相同或这是通用 Rust ABI 证明。

guest `--observe-preparation` RC=0，11 roots Ready、mask=2047，preparation 含2 actions/2 nodes、normal_workspace_count=1，`result_ok`/`ready_committed` 均为真。record 为396B、SHA `8516b1074b419c6afd3019976ff76b8784aa23da1b83b0bb871e135905fd3538`。Root 对完整104B CatalogBinding 和完整 catalog body 与独立签名 selector/config 核对，并重新执行**原未改** C4 verdict，RC=0、roles 1–11及全部 Ready digests 匹配固定 profile。此为保存实际 trace 的独立 event/数值重放，Root 没有新运行 QEMU；C4 中 Identity 先 Ready 的事实仍在，不能证明 M1 Identity 未就绪场景。

实现方最终原 formal 的14组 Rust 结果累计3681次 passed、10 ignored、0 failed，实际 RV64/ELF/profile和原 stack proofs 保留。HS为123568/131072B，SoS bootstrap为63632/65536B，51 runtime roots最大424784/507904B；native roots最大115552/131072B，Assembler为28736/131072B。**完整 formal 仍 RC=1**：PID808/800、raw HPA/GPA626/610，fixed megapage235/236。前两项仍超限；本轮没有重设 baseline、放宽 classifier 或以局部测试宣称总门通过。初轮 host golden/slot/fixture 失败与最终修正后的结果分别保留。

实现方[原归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-assembler-seed-dependencies.tar.xz)为18278516B、SHA `752561ef50b35abfd71b7852badebb175d8abf555bb434d594f9831d6adcdf40`；842文件成员含清单和841 payload，逐成员长度/SHA通过，643份 fixed inputs与固定 Git bytes/SHA/mode、两个 tombstones、15 ELF、profile、formal 和 guest 均核对。Luna 初次以 source baseline c1ee核 tombstones 而报两处不符，改用实际固定提交 c096后通过；原读取错误保留，未改写历史归档，也不是产品问题。

本轮签收只关闭原迁移任务中的 preparation 依赖局部闭包。下一片继续审计原 B1 actual producer：优先核现有 Audit artifact 在两个本地 root 输入中的 exact role/context/grants/provenance，复用既有 owner；完整 M1 启动及 F1/F2/BP3 的真实消费者继续逐项取得运行证据。
