# B1 SYSTEM Package 固定提交独立审计（2026-10-06）

审计对象为实现提交 `b421e28cd1912de644023d8a0ebaf1d6319e0132`，父提交 `09f5ac6e2ef657ae1309ef6ac38522eb6a8b1c6d`。逐项对照原 C5 B1 2.2/2.3、M1 boot source/composition、原 Package/Catalog/heap 合同。本片可接受为 **SYSTEM Package 局部制品与 target 编译闭包**；完整两 VM 启动、登录、shell、普通应用及 `/app`、`/deps` 均未据此验收。

Root 没有修改产品实现、读取受保护私钥或执行 formal/QEMU。WIP 阶段确认的完整构建输入复验缺口已先写入原 [B1 检查合同](../../c5-normal-workspace-runtime/evidence/20261006-b1-m1-package-artifact.md)，再由实现方修复；下述固定版负例与实际 ELF 独立复验通过。本片没有新增仍待修复的确定问题。既有架构债务留在原任务，未混入此改动。

## 逐项 task/spec 核对

| 合同 | 固定实现与独立核对 | 结论与范围 |
| --- | --- | --- |
| B1 2.2 同一 pre-ELF 输入 | 原 checked `M1RawStoreRootBuildProfile`、原 source emitter；Root 从固定测试重新输出 source，与 peer byte-equal，再独立编译。实际 ELF 的原 200B metadata 与全部角色、九 caller/domain/mask、reserved 零字节逐项对照。 | 本地输入到 ELF 闭合；不是最终完整 machine profile 批准。 |
| 完整 profile 复验 | 原 `PackageRootArtifact` 保存完整 `Option<profile>`；M1 getter 先比较全等，再核 Ready/context/object。仅改 Audit role 或未消费的 normal domain/mask 时 Ready 不变，构建和 getter 均拒绝。 | 修复确认；局部 Ready 相同不再替代完整输入相同。 |
| SYSTEM Package seed | 固定 local index7/object31，Audit bit2 + Raw bit5，mask36；实际 Package/Assembler role 从语义 binding 取值。 | M1 fixture role19/41 可正确消费；未凭 fixture 批准整机 grant。 |
| 原 C4 入口与 Native ABI | 原 C4 Ready v5 wrapper/golden保留；M1 Ready v6 绑定消费的角色与 Package domain/mask。两种 ELF/工件互拒；保持 OSABI0、NoRelocations、专用 Raw window 和原 provenance gate。 | 原 C4 合同没有被新 M1 metadata 解释覆盖。 |
| Raw 权限 | M1 target/builder 仅接受原 DescribeSession、ReadObjectRange、ReadRef，精确 mask7。Root 单独测试缺 MM、缺 verifier、缺 profile、mask3；peer另有 mask15。 | 四个 Root 拒绝均命中精确诊断 RC101；域仍由 kernel Receive grant 选择。 |
| StartupData/Catalog trust | 原 CatalogBinding、provenance epoch/roster、零 argv/NoEnvironment、五 handles/MM v3策略在完整 owner 内复验。Catalog caller先认证，才读 catalog/写映射。 | 原业务81/default与88/C4测试通过；未放开 ordinary/normal caller。 |
| Catalog/heap 生命周期 | 原所有历史成功闭包和 winner 检查在 Ready 前完成；record/mapping scratch在 Ready 前释放，catalog保留到 D90；Raw 独立一页，heap通过MM reserve/commit。 | 周边10文件相对父提交不变；真实运行与整代回收仍归原 B1/B2。 |
| B1 2.5 失败消费者 | 本片仅保留 Package ReadyFailed/D90，未实现新的 seed/Foundation orchestration。 | 2.5 保持开放：PM 终态观察、合法 Wait/Close、依赖范围阻止就绪与资源回收必须共同交付。 |
| 用户运行闭环 | 本片不生产完整9/4根、两个kernel/source/handoff、唯一provisioning或可信 normal transport。 | B1 2.2/2.3 未勾选；Terminal登录、shell、F1/F2普通launch与应用/deps继续开放。 |

原 owner 仅暴露 immutable 字节借用与值 getter。新检查没有增设 profile、registry、grant 或运行时权限。完整机器仍须把 RawStore、Package、Assembler 的实际编译输入，与最终 topology、MM/driver/Catalog grants、唯一 provisioning 在同一代对账；公开局部 fixture 的其他八 caller mask1 不充当最终业务授权。

## Root 执行与实际工件

冻结 476 份 Git 输入，共 10739869B；peer 的 210 份实际 repository 编译输入全部与固定提交逐字节 join。所有编译只读 Root 自有 frozen checkout，不依赖工作树 WIP。稳定 host 与 pinned nightly-2026-07-20、locked/offline、jobs2/incremental0；两种 cross严格复用原 `crates/boot/verify-formal-abi.sh:73-77` 的 Package LTO/codegen，build-std为 core,alloc,compiler_builtins。

22 条 Root Cargo 命令：16 条 host 测试、2 次独立 RV64 build、4 次精确预期编译拒绝。测试执行183次，**102个不同测试**，失败0、ignored0；其中默认业务81项与 C4/MM业务88项有81个同名测试，按配置复跑已明确计数。13个针对性用例加显式实际双 ELF producer1项不重复；不会把 peer 的163/14 ignored或其他审计用例相加。实际双 ELF ignored用例经显式 `--ignored --exact` 执行，保留其一项成功结果，不代表另外ignored测试已运行。

Root 重新生成源码、两次 cross ELF、各自 plan/image/context/handles/provenance/facts 共 **15 项**与 peer 逐字节一致。两个实际 ELF 均通过原完整 producer；单字节 metadata 篡改、readonly、错完整profile、旧/新入口互拒在实际用例中验证。

| 项目 | C4 | M1 |
| --- | --- | --- |
| ELF bytes | 363824 | 363952 |
| ELF SHA256 | `1adb33de28bed83c845dbc6f0c7e6dec0e8fdda27c3d3eaffd444923c999695d` | `8ac329dccd2807b4ceef344348297c7d3d2191181c2f3472fc461f4f7c4fcffa` |
| Ready | `28f5b62b88ab0b0647388c9400e1195177d8e461e707431c0f50c463bc3a4411` | `a9ae842e21e3eb9ea1960f33b007aa63ee8f8e376489ee6ab70f7e50d3f94f6b` |
| PackageRevision | `19f225163f572ce8e94d7ccc27ef588af3c9692410b6005fa707be5caf829483` | `437b51bbe59c8bebb8693d4c06fbef9909b88e04653a0c74ce342733ef39676c` |
| plan/image/mapped bytes | 512 / 589824 / 724992 | 512 / 589824 / 724992 |
| mappings/handles/Raw window | 6 / 5 / 4096B | 6 / 5 / 4096B |
| role/deps/object | 8 / 32 / 35 | 19 / 36 / 31 |

独立字节解析核四 LOAD：RX text、R rodata、RW Ordinary data/BSS、RW 零文件 Raw页；128KiB Ordinary stack，全部六 mappings为 Ordinary。M1 metadata只在一个 PF_R LOAD 与 `.rodata` 中，200B SHA256 `17a136bf2feae0365695c8a8cfa81d4f8772ea885e9148763295995060967d1c`。两种 ELF 的加载字节并非全等，Ready/PackageRevision亦不同，不能套用 Entropy片的加载字节相等结论。

724992B仅为初始 wired mappings，**不含另向MM预留的2MiB/512页heap**。reserve、commit、总resident及两VM inventory Frozen的完整预算仍待实际全代核算。本地fixture的role77/83/19/41、domains `[90,10,70,20,80,30,50,40,60]`、synthetic provenance、公开 signing seed0x93/trust epoch7、workspace/generation/identity/charge均1、Catalog146B都只证明内部一致；未证明生产信任批准或真实catalog内容。

## 错误历史与证据边界

peer 首轮缺 alloc 的 E0463，及加 alloc 后遗漏原 LTO 导致实际 producer `UnsupportedProgramHeader`，保留在原归档；恢复既有正式 recipe 后才获接受，未放宽 gate。Root 没有把这些 recipe 错误列为产品缺陷。

Root 初次准备脚本的模块、feature、摘要/目录/host配置等七项工具问题在执行前发现，原件与读回保留；执行版本沿已验证的最小 runner结构修正。首轮业务默认配置 Cargo RC0/81 passed，但 Root计数 oracle误用 C4的88，脚本停止；保留原脚本、日志、执行JSON和失败解释，再只补 C4/MM配置与剩余阶段，没有重跑13个已通过针对性用例。静态QA一度把缺少额外210-count断言误作失败，已用实际全量210 join读回纠正，原件保留。上述是审计工具错误，不是产品失败，最终结果没有覆盖其历史。

原始 Cargo `.d` 115 份；成功两次 cross 后即时另存阶段 `.d`，避免后续拒绝覆盖输入归属。compiler-reported repository paths 180 项回连冻结Git/保留源码；external/toolchain 934 项只保存hash，7份编译器/测试binary只保留hash。明确正/负生成profile源码2份保留，target-generated0、unresolved0。选定476份输入不等于全部均被编译器读取；external cache不是完整immutable环境快照。

删除前逐member验证的是中间归档：6087566B、SHA256 `88935603425de2ba9faf39c58195b1df41b2550943ced991c90e4da0d8254ff0`，1061 members/1060 indexed payloads。清理后追加 `owned-cleanup-receipt.json`，再重打包为下列最终归档并全员读回；不宣称最终tar已在删除前存在。清理严格匹配Root自有 `/tmp/scriptos-root-b1-m1-package-elf-review-20261006-b421e28cd191` 的1572个唯一file inode。移除 625280309 logicalB / 629444608 allocatedB（约600MiB），其中Cargo 613356789 logicalB；foreign target删除0、私钥访问0、产品改动0、formal/QEMU命令0。没有留运行中的Root Cargo session。

[固定证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-m1-package-elf-fixed-20261006.tar.gz)：6087995B，SHA256 `5cff60293e263b1a9606619aa9b9ba28df649169b98124eee458e7594468470d`，1062 members/1061 indexed payloads，25011577 payloadB，全员逐字节读回相等。[机器索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-m1-package-elf-fixed-20261006-manifest.json)关联本报告、固定输入、命令与清理事实。报告/索引、归档后的最终QA及发布/goal进度收据不嵌入此tar，避免自引用；原Cargo/ELF/输入/工具错误与清理收据均已保存。

本次是持续OS审计的一个完成片，不是整OS目标完成，也不以局部测试清单代替实际登录、shell和 `/app`、`/deps` 验收。
