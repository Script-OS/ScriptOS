# F1 2.1.1：SYSTEM assembler 的实际 source 输入

## 交付边界

父提交 `46af4d746e1cfe26928086a3e775087d4e744d60`。本片关闭机器批准的不可变 source 输入到唯一 assembler 读取的闭环。source 是完整 SOSWSEL2，不是 AssemblyRevision 或启动权。原 BootstrapPreparationHead 仍指向 bootstrap catalog preparation；完整 F1 2.1、F2、BP1/BP2/BP3、NORMAL、普通应用、登录和 shell 保持开放。

原 checked Native composition/Action/LoadPlan checker 唯一构造只读 `CheckedBootNativeSource`。原机器输入独立固定 workspace 1、静态 generation 1、assembler domain 4、SYSTEM/run、source 长度 1004、原 EntryContract `77×16` 和全部十一项 ResourceLimits。source ObjectId 为 `a2c2f854cddf55b8e3a78189a912b22696cfeb54f0a5ec5c3d7a0a2057c6df19`；原 producer 在 root ELF、两 kernel 和最终 Manifest 前核全部字段，最终 root image digest/Ready 覆盖同一选择。

BootRoot assembler provisioning 硬切 376 bytes（CatalogBinding 104 + canonical SOSBSRC1 272）；旧 104 拒绝。readonly metadata 硬切 M1ASM002/496 bytes。Some source 的 SYSTEM Ready v9 包含全部 272 bytes；None 保持原 preparation-only Ready 范围。普通 StartupData header revision 2 与 Native major 13 未改。合同见 [Native v13.0 §3](../../../../docs/interfaces/kernel-abi/native-abi-v13.0.md)。

原 fresh RawStore authoring 使用一次格式化/Open，在 Package domain 1 保留原两个 packages，在 assembler domain 4 建立 source 对象 claim 和直接 immutable business Ref。domain 2 是 Identity。Ref 不递归保留 Package 闭包；独立 per-domain quota 不存在，原 global geometry/COW capacity 和 claim closure charge 门保持。

唯一 assembler Entry 核 sealed workspace/role、StartupData 与编译输入，全字段批准后，先完成原 preparation 恢复/持久化，再通过原 Raw transport 核 session/store、固定 Ref、逐范围 exact bytes/Raw ObjectId。原 caller-owned scratch 顺序复用：旧 preparation 154660 bytes 需要 5 个 32 KiB heap 页，上界 256 KiB source 需要 8 页，对应 minimum startup budget 40/64 个 4 KiB 页。临时 heap/window 沿原 owner 释放后才 Ready。transferred owner-page 借用不跨 IPC；source 的语义借用在 decommit 前结束。

## 实际验证

证据 envelope 为 `/tmp/scriptos-f1-native-source-evidence-20261008`。所有 actual build 输入保存在 producer 的 source inventory、命令/受控环境/dep-info、实际 ELF 与 include 收据中；628 项 repository 输入在 producer 前后及交付前相同。producer 使用固定 `nightly-2026-07-20`、jobs 2、incremental 0、独占外部 target，全部顶层 Cargo `--offline --locked`。签名私钥仅传外部路径，不复制私钥 bytes。

| 门 | 实际结果 |
| --- | --- |
| host Raw source transport | 4 passed / 0 failed：正确分块读取；wrong store/Ref；截断、长度漂移、替换 bytes；terminal/custody 失败即停止 |
| host source codec / StartupData | 3 / 5 passed，0 failed；canonical shape、SYSTEM realm/limits、旧长度拒绝 |
| packaging lib | 199 passed / 0 failed / 21 ignored，保留原 ignored 原因 |
| assembler host 范围 | 53 passed / 0 failed；包含原 preparation/runtime 与 source transport |
| 原完整 producer | 20 calls 全 RC=0；17 retained compiler artifacts 与逐份收据匹配；`runtime_admission=false` |
| 原 HS stack verifier | `_start` 123552 bytes / 128 KiB 上界，PASS |
| 原 SYSTEM9 首次观察器 | PASS，21 events，九个 canonical Ready/reply；assembler source Ready digest `a033e15a3ed70cd4019f39749b06c2c3a5187a029ce4a11f11a8978b546ecb07` |
| 首次运行磁盘重启 | PASS，21 events，同一 source Ready digest；原 Ready 检查未变，外部复制版只增加明确 prior-run raw 输入与稳定性核对 |
| source business Ref 缺失 | PASS，19 events；其他八个 Ready/reply 后 assembler Source stage 12、WrongState 22 的 ReadyFailed request，digest `e537d0e79d451e6912fdb544d3b26318c73d04810724200ef16be669965e5094` |

host 日志没有保存原始 argv；归档只保全实际终态日志与结果，不伪造原命令记录。Raw fresh-domain 7/7 已在前一独立 change 交付；本片的完整 packaging 结果也覆盖它。前置 codec 类型、fail-fast 测试断言和构造表示的问题已修正；这些初版日志不作为最终通过结果。原实际 producer 在固定当前产品输入上执行，host 旧日志不扩称为整机验收。限定 diff/OpenSpec strict RC=0；默认 rustfmt 只报 module 次序（含原有声明），显式保留 module 顺序的 `skip_children=true,reorder_modules=false` 检查 RC=0，产品 bytes 未改；两个结果和真实命令均保全。

负向 fixture 是 baseline raw 的私有副本。外部 harness 使用原 typed RefCAS/COW/allocator/transaction/anchor 与两次 fsync，只删除 domain 4 source business Ref。原完整 mount 与 range verifier 在运行前后均确认 source 对象、claim、1004 bytes/Raw ObjectId 有效。offline fixture 与 baseline 的整个 68157440-byte protected prefix 相同；五份磁盘的批准 boot slots `[1048576,68157440)` 逐字相同，实际 guest 正常更新 control 页 4096/8192，不能声称运行盘整个 prefix 未变。未 ReleaseObject、未损坏页、未伪造 claim。观察器严格核八组 Ready/reply、Source stage/status/digest；只观察 ReadyFailed request，**未观察 D90 completion/refund**。外部 observer/harness 源、差异、实际磁盘、事件和全部结果保全，不修改产品入口或插入观测事件。

| 实际磁盘 | anchor | source Ref sequence | preparation Head sequence |
| --- | ---: | ---: | ---: |
| producer baseline | 21 | 21 | 0（缺失） |
| first run | 24 | 21 | 24 |
| restart run | 25 | 21 | 24（恢复同一 Head） |
| negative input | 22 | 0（缺失） | 0（缺失） |
| negative run | 25 | 0（缺失） | 25 |

三个运行盘中的 Head ObjectId 均为 `711f6ca08ebd5c3847668fe291b0e720e6cb38b7d9e3d5d3d726d16792b6673e`。baseline raw 100663296 bytes，SHA-256 `f683931a2fc304eaeb6aae9cad1b324722630a5e9e14dec9bd06ff9d39d26718`。

## 保全与剩余工作

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261008-f1-boot-source-input.tar.xz)包含原完整 producer、五份 raw、三个 guest 收据/事件、原 HS 栈输出、host 日志、外部 harness/observer 及全部 628 个固定 repository source 输入。长度、SHA-256、逐成员回读及外部 freeze 见[归档回执](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261008-f1-boot-source-input-archive.json)。在 commit/push 与逐成员回读后仅清理本片两个独占 Cargo targets 和五份已归档 raw 缓存；不清理其他 agent 的目录或共享 target。

source 成功读取不认证运行 Assembly、不提供普通 LaunchAuthority、完整闭包保留、guest checked plan、MM Prepared 或普通 SYSTEM Ready。下一片沿原 source/Package checker 和原 MM/lifecycle/Start owner 接通生产路径，不使用 test-only mapping/LA helper，不将 Building 或只读事实称为 Prepared。
