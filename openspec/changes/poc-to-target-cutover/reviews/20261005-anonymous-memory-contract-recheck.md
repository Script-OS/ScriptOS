# AnonymousMemory 执行契约 R1–R4 独立复审（2026-10-05）

`deefa672fb33f30a25721a93c43c3814dac56bc8` 闭合了[上轮复审](20261005-native-trap-safety-recheck.md)确认的公开安全执行缺口。本轮按[原 follow-up R1–R4](../../native-trap-rust-safety-boundary/followups/20261005-anonymous-memory-execution-contract.md)核对 12 项：safe raw invoke 和 safe AnonymousMemory poll 均得到准确调用位置的 E0133；纯状态操作、合法 unsafe 执行及安全 heap 外观可编译；五组原 host suites 302 次执行、287 个唯一身份全部通过，原 54 项全部覆盖。

两个实际 RV64 consumer ELF 也已独立构建。没有确认新的实现缺陷，不另建重叠 change；本轮不改生产或原 task checkbox。源码、命令、原输出、编译 fixture、原 owner ZIP 和完整 ELF 见[证据 manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/anonymous-memory-contract-recheck-20261005/manifest.json)。限定接受的是这个 client 的 Rust 执行契约；整代 profile、完整 formal、签名/guest 和登录/shell/普通 `/app`、`/deps` 仍须各自的实际证据。

## 固定来源与历史收据

修复 parent 是 `66e78d11e6fc0aa775dc03dff04a26195bc724c6`。六条提交路径中，生产仅为 `runtime-native/src/memory.rs` 的 unsafe 声明/契约/局部注释，以及 `heap.rs` 的 owner 证明注释；其它为 README、follow-up、owner Markdown 与 ZIP。没有新协议、字段、registry、容量或执行器。

host 的 570 个唯一路径采用上轮已保存的输入集合，但每个字节重新从 deefa672 Git blob 读取，包含既有二进制测试 fixture 与公开 builder.pub；没有使用旧缓存或工作树 WIP。566 路径与上轮 c802 字节相同，四个不同路径是 memory、heap、boot_generation 和 machine profile。目标另加入同一 deefa 的 JSON spec，repository input 共 571 个。

输入清单含 570 个 host 标签和十个 parent/fix 差异快照，共 580 个唯一 `(snapshot,path)` 标签，但只有 578 个 `(revision,path)`：fix 和 host 同时保留了相同的 memory/heap 副本。两个副本逐字匹配，未把它们计入额外 repository input。R1–R4 的四个勾选声明由冻结原文核对，勾选本身不代替下面的源码与实测。

原[owner 收据](../../native-trap-rust-safety-boundary/evidence/20261005-anonymous-memory-execution-contract.md)的 ZIP 为 51,493 bytes、30 members，SHA-256 `0e7d7aa0c750ee936e9c7d79ae26d8ec641bf5c1e043c035816dcd855cd85ab1`，CRC 和十条命令的 stdout/stderr 摘要全部核对。489 个声明输入分别是 486 repository 路径与三个诊断 fixture，全部与 deefa Git/ZIP 对应字节相符。ZIP 对 repository 输入只保存哈希，另保存三个诊断 fixture 的完整文件；本轮另外保全所用完整冻结字节。

## 12 项 task/spec 对账

| 项 | 原任务 | 独立结论 |
|---|---|---|
| AM01 | R1；begin 与真实 effect | `new`/`begin` 只校验 scalar shape、顺序与保存请求，不执行硬件。Start 以后 provider 可异步推进；MM 的 authenticated caller/reservation/range 与 kernel source ownership 不包含 Rust borrow 信息。原 effect 因果链保留。 |
| AM02 | R1；Decommit 与 Release | kernel `close_live_anonymous_range` 预检后实际撤 leaf/关闭 attachment，再进入不可逆 CommitPending。Whole-reservation Release 先要求已空，不能把它描述为隐式批量 Decommit；修复未更改这些机制。 |
| AM03 | R2；原执行入口 | 冻结 `memory.rs:189` 为 target-only `pub unsafe fn poll`。# Safety 要求 client、handles/control storage 活跃、wired 且在 affected payload 外；执行可能改变 mapping 前结束受影响 Rust 引用。旧“串行化即无活跃引用”的注释已移除。 |
| AM04 | R2；跨 poll 的 lifetime | 契约明确 effect 可在 Start 后、completion 前发生；Pending、错误、cancel、Close、drop 与 unknown 不允许提前恢复 payload 访问，直到 definitive result 允许重建访问。没有把“一次同步 trap 返回”替代 MM 终态。 |
| AM05 | R2；同步字节 | Snapshot 的 initialized descriptor 和 TakeResult 的 initialized array 始终在相应同步访问期间活跃；成功/length/envelope/matching reply 检查先于 interpretation。新契约接合 caller 的外部存储义务，没有改数据 wire。 |
| AM06 | R2；纯 seam 与无旁路 | pure new/begin、TrapCall codec 和只调用受限 callback 的 poll_with 保持安全。poll_with 本体仅控制值/本地初始化字节，不自行执行 hardware；真实 raw closure 仍必须承担 unsafe。没有 public safe arbitrary TrapCall forwarder。 |
| AM07 | R1/R2；NativeHeap owner | unsafe new 已限定唯一实际 MM stream、wired metadata/object、payload 与控制区分离，以及禁止外部访问/释放。安全 poll 通过原 unsafe poll_with 执行；它没有调用低层 unsafe poll 来绕过声明，也没有宣称任意 client 具备同等 owner。 |
| AM08 | R2；backing quarantine | mem 的 prepare_decommit 先检查整个范围：live/remote-pending、large head/tail 均拒绝；之后 detach reusable queues 并保存 exact change。finish/abort 要求 exact pending，unknown 不恢复队列。NativeHeap 在 completion/匹配 change 后才 expose Commit 或 finish Decommit，Release 要求 can_release。 |
| AM09 | R2；真实 heap consumers | Package/Assembler Entry 的 unsafe constructor 使用 wired BSS/metadata 与 disjoint payload；Package allocator 没有跨 verifier re-entry 持有 mutable heap borrow。Assembler preparation 返回 value facts，payload slice 结束、dealloc 后才 decommit/finish/release。周边生产逻辑未修改。 |
| AM10 | R3；拒绝与合法控制 | 四个 ScriptOS RV64 compile-only crate 覆盖两条拒绝及多项合法控制：safe raw invoke E0133（line 5），旧 safe client poll E0133（line 22）；raw+client 的有契约 unsafe 调用及安全 NativeHeap poll RC0；forbid unsafe 的 pure TrapCall/new/begin Decommit/Release/callback RC0。所有 fixture 未执行。 |
| AM11 | R4；host 和 target | 五次 no-run 与五个原 libtest 均 RC0，302/287、原54/54身份已逐项对账，C4 includes memory/heap 原测试。Package 与 Assembler 按原不同 feature/std/codegen/linker 独立 release link 成功；不是把 Package features 强加给 Assembler 的混合构建。 |
| AM12 | R4；证据与剩余门 | 保留 owner 的 excluded feature-mix RC101 和本轮纯准备脚本问题；命令 UTC/env/RC、570 input pre/post hash、完整 ELF、archive readback 和独占 Cargo 清理记录分别保存。接受范围不覆盖 profile/full formal/sign/guest，也不打开新的 C5 用户闭环。 |

Rust 引用有效性与别名义务必须由真实 owner/caller 保证，unsafe 声明使编译器要求显式承担该契约；它本身不验证每个运行实例的前提。[Rust Reference](https://doc.rust-lang.org/stable/reference/behavior-considered-undefined.html) 支持这一语言层区别。Atlas 返回旧的 poll line 155，incoming 结果仅限 focus；本轮逐项结论均以冻结 Git 的 line 189 与实际编译为准，没有把 stale index 或空调用图当成当前源码证明。

R1 的实际 effect/owner 差异、R2 的原执行边界与跨 uncertainty 义务、R3 的拒绝/合法控制、R4 的有限 host/target/收据闭环都在本限定范围成立。原五项和四个 follow-up checkbox 保留；本轮不以它们推断全 OS 已审计完成。

## 本轮独立实测

| 检查 | 实际结果 |
|---|---|
| runtime-native default lib | 15/15。 |
| shared kernel_abi::tests:: filter | 39/39。 |
| runtime-native C4 lib | 34/34，包含 memory unknown/replay 与 heap backing/quarantine。 |
| system-services default lib / scriptos-pm | 207/207、7/7。 |
| 总数与原集 | 302 executions / 287 `(package,target,name)` 唯一项；15 个 default Native 项又在 C4 配置执行，0 failed/ignored。原54身份全部覆盖。 |
| 四组 target fixture | raw-safe、anonymous-safe 两个准确 E0133/RC101；raw-legal、pure-constructor 控制 RC0；未 link 或执行 fixture。 |
| Package 实际 ELF | 359,728 bytes，SHA-256 `f2f74e24aa2edc90f383ed020da1a689c81f857f7a988b7206e97e36ffc625ea`，与 c802 本轮比较相同。 |
| Assembler 实际 ELF | 149,384 bytes，SHA-256 `c9df7435d69791cef5dcf98b98485b1934a5409ff5f9de9c47bb27613ee29bb2`；旧 c802 为 149,392 bytes / `9740d51cf398ac6e9d3b516cd10be6ec379135f7530fa9e4ac8dc25b1c936d75`。 |

两条 ELF build 使用 nightly-2026-07-20、原正式 script 的 release/JSON target/emit-stack-sizes/PIE linker contract，另加 locked/offline。Package 采用 core,alloc、package-verification 与原 LTO，Assembler 为 core-only/C4。本轮未运行 ELF shape、call-depth/栈门或生成整代 profile；不能把成功 link 等同这些门通过。实际 Assembler 摘要不同，正式生成投影必须使用新一代完整工件，不能沿用上轮 profile 的 digest。

owner 的 first mixed-feature check 为 RC101，按不受支持的合并 feature 配置排除并保留 raw 输出；合法 split checks 另有 RC0。本轮四条 target fixture 的两个 RC101 是预期 compile rejection。冻结准备首次误要求新版 heap 的长度等于旧 c802，另一次 runner 误读 host/host/source；两次均在 Cargo 前停止，实际后续五组编译和测试全通过，没有补造产品执行。最初 R-task 提取器为空的情况已按冻结全文校正并记录。独立读回器首次误写 PM target 身份，随后两次把三个 version/lock 准备命令并入四个 fixture 比较，均在断言处停止；原脚本、manifest 和失败说明保留，按准确身份及 command label 修正后通过。独立 QA 的首个 metadata adapter 也因 schema KeyError 停下，原 stderr 与修正后的 PASS 一并保存。没有重跑已通过产品 suites。

archive 与独立 QA 读回后，只移除本轮独占源码副本、Cargo caches 和复制 ELF，保存完整证据与清理字节数。下一轮继续审计实际正式 profile/启动阻断及其它 task/spec；签名/guest、登录、shell 和普通 app/deps 的证明继续由各自阶段提供。
