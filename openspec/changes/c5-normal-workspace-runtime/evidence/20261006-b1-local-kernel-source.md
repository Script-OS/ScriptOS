# B1 pre-ELF 本地源码投影与后置对账

## Scope

本切片实现原 B1 2.2 的 host 编译前置，依据 [D125 无环构建边界](../../../../docs/decisions/D125-machine-generation-manifest.md#m1-两-kernel-的无环构建边界2026-10-05)与 [M1 source §1.1](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#11-无环构建与局部批准输入)。它交付无权威 typed 源码生成与数据对账，**不是完整 machine producer**。B1 2.2/2.3、真实双 VM、签名源和 guest 继续开放。

产品基线为 `27476beb236f1112f32716ec205eb5597a61ef83`。本轮不修改旧正式入口、checked C4 profile、source/slot/control 字节或 topology v3 preimage，也不删去旧入口的完整 machine digest 比较。

## Implementation

- `shared::M1WorkspaceBootPolicyProfile::check_local_roots` 提取原构造器的本地九/四根、runtime memory、PM/MM/seed 依赖及 Device publication 检查，返回同一个已有 root profile。最终 `new` 仍先做此检查，再拒绝零 ELF revision、plan/image 摘要；不增加占位批准或新 policy 实体。
- `packaging::c3_profile::emit_m1_local_kernel_source` 复用完整 root/grant/内存序列化器，加本 VM 的 SYSTEM/normal 选择、非零 machine epoch、三个 placement window、stack/page-table 大小。image object index 必须等于本地固定布局，大小复用原 kernel ELF builder 的范围/对齐检查。stack 容量按原 producer 的低/高两页 guard 计算总 span，page-table 则按原无 guard span 检查。
- 此生成 API 不接收自身/peer kernel revision、kernel pair digest、完整 topology/machine digest 或逐代 source/bundle digest；不需要先伪造最终 ELF 身份。
- `check_m1_local_kernel_source` 从后置完整 workspace profile 取得本地类型与 roots，按相同 epoch/placement/build 参数重发源码，逐字节比较。任何本地事实漂移或源字节变化均拒绝；后置三项 kernel 摘要不再写回早期源码。

此对账只检查数据。调用方仍须由唯一 provisioning source 验证实际 root artifacts 和 provenance、审阅局部投影、构建同源 kernel ELF，再沿既有 `build_approved_m1_kernel_elf_artifact` 和 source encoder 核真实 revision/pair。三个摘要变化不影响早期源码，不能解释为放宽实际 ELF 批准。

## Validation

测试命令、返回码、原始日志及最终源码指纹见[同名归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-local-kernel-source.tar.gz)。本轮使用明确合成的九根 SYSTEM/四根 normal 画像，未把重排旧十一根当作 M1 工件。

| 门 | 结果 |
|---|---|
| shared 默认 library | 229 passed，RC=0 |
| shared `boot-handoff` library | 272 passed，RC=0 |
| packaging library，guard 修复后 | 148 passed、10 ignored，RC=0 |
| 本地 source integration，guard 修复后 | 5 passed，RC=0；生成两侧源码并真实编译/运行 |
| shared `boot-handoff` RV64 `no_std` check | RC=0；不是 kernel ELF build |
| 四修改源码 rustfmt、两 change OpenSpec strict、diff check | 通过 |

首轮与 guard 修正后的日志均保留。shared 与 kernel ELF builder 源码在两轮间不变；最终 packaging 与 source integration 对修后的 emitter 复验。最终 643 项构建输入有 Git 基线与字节/mode/SHA-256 清单，四修改源在包内保全；这是最终指纹，不声称所有初轮命令都做了整树前后冻结。

SYSTEM 合成源码为 32528 字节，BLAKE3 文件指纹 `487ade6d1df57fa5c948c4e789cd8a1192b836e676d4707e1078ee7933ce9972`；normal 为 15230 字节，指纹 `51a3b6ead58eecad48808521a115f721a610f01b6069b8741260b9fb58b6bb2f`。这些是测试输出的文件指纹，不是新增 runtime 摘要域或批准。

生成源码的 host 编译/运行回读覆盖完整 root policy 摘要及 VM/epoch/三个 placement window/stack/page-table 值；拒绝错 VM、零 epoch、缺内存画像、旧十一根、错误 object index、无效大小或 placement 超限。后置对账覆盖 root/workspace/Ready/grant/依赖/内存/placement/epoch/尺寸漂移，并证明最终三项 kernel 摘要不会反向进入编译输入。

review agent 在提交前指出 stack span 漏掉 guard。新增用例先在未修 emitter 上实际返回 RC=101：128 KiB window 错误接受 124 KiB stack。修正后两 VM 均接受 120 KiB stack 的双 guard exact-fit，拒绝 124/128 KiB；无 guard 的 128 KiB page-table exact-fit 保持接受，132 KiB 拒绝。最初测试过滤串未匹配函数，RC=0 但运行零例；该 harness 错误及随后正确完整名称的失败日志也保留，零例不算通过证据。

未执行本地 SoS adapter、HiveBase 私有 handoff、真实九/四根 artifact/provenance producer、完整 machine manifest、签名 raw、资源物化、QEMU 或重启。历史 ABI11 和 C4 工件证据保持各自固定输入，不作为此切片的当前 kernel ELF 验收。

归档为 215750 字节，SHA-256 `6e94b9771bc6041a74ff27b940e79632799162747c7072101f3143981dfe4f8a`；49 个成员，48 项清单内容逐文件核对字节数及 SHA-256。

## Disk

使用本轮独占的 `/tmp/scriptos-m1-local-input-target-20261006`，未使用或清理共享 target。首轮日志/源码保全后已清理 385684507 字节文件（379272 KiB 分配）；guard 复验重新使用同一本轮目录，最终再清理 323768751 字节文件（324936 KiB 分配）。两轮均在已结束的自有构建之后删除精确目录，并保留收据。
