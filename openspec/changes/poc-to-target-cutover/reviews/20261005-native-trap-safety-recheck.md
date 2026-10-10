# Native trap Rust 执行边界逐项复审（2026-10-05）

`4b970a93057f856cf4232fe0faa1ae0ba6cdc908` 已闭合原 raw `invoke` 的 safe 执行缺口，但原 task 1.3 的 mapping consumer 接合仍有一个 P2：公开安全的 `AnonymousMemory::poll` 以协议串行化代替 payload 引用寿命证明。已在原 change 记录 [R1–R4 follow-up](../../native-trap-rust-safety-boundary/followups/20261005-anonymous-memory-execution-contract.md)。本轮只审计、立项和保存诊断，没有修改生产代码或原五项 checkbox。

五组 host suites 共 302 次执行、287 个唯一测试身份全部通过；原 54 项身份全部覆盖。独立 ScriptOS RV64 编译准确拒绝 safe raw invoke，却接受 `forbid(unsafe_code)` 的 AnonymousMemory 执行 fixture。原合同构建十二个真实 ELF（十一 SYSTEM roots 与 probe）通过。这些通过结果验证签名迁移与合法构建，不消除公开 API 的寿命缺口。

完整输入、命令、原始输出、编译 fixture 和 ELF 见[证据 manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-trap-safety-recheck-20261005/manifest.json)。本轮没有执行这些 compile-only fixture，也没有运行签名链、QEMU、硬件或登录/shell/普通 `/app`、`/deps` 的用户闭环。

## 同源输入与观察范围

修复提交的 parent 是 `a0a3c00e69b15dd8edf0e73c088069be354f4f15`。差异为 30 个路径，其中 26 个 Rust 文件与四个原 owner 文档。初始 inventory 固定在 `c802da8fc6474ec036a7dc46cdd712d6672935c0`；被复审的 30 个路径与 4b970a93 相同。64 个 `(snapshot,path)` 标签记录全部唯一，但按 `(revision,path)` 是 60 个不同源码快照：四个 selected-baseline 重复保存 baseline 的 runtime 文件。原记录保留，对账注明这四个重复，没有把它们当作额外输入或 fix parent 全文；parent 差异另保存 Git diff。

host 输入最终为 570 项：554 个 tracked text、11 个服务 include_bytes fixture、四个 shared binary fixture，另补一个原 Git 跟踪的 32-byte 公开 `builder.pub` 测试 fixture。首次 services 编译漏含最后一项，RC101；从 c802 Git blob 补入后该编译及 PM 编译 RC0，随后五组 libtest 均 RC0。`commands.json` 的初始 source_count=569 保留为原记录，最终 source_count_after_fixture_supplement/source_inputs_verified=570；不改写首次失败。

目标检查额外读取同一 c802 的 `targets/scriptos-rv64.json`，整体共 571 个不同 repository input 路径。fixture 是诊断输入，不计入 repository input。执行期间 HEAD 因并行实施前进，但冻结副本没有混入工作树中的架构正文或其它实现。本轮结论只覆盖 c802/4b 的 Native 边界，新 follow-up 修复另行复审。

词法库存包含 35 个直接 invoke 命中和 28 个多行 `&mut |call|` 窗口；这不是完整语义调用图。Atlas 的 focus 查询用于定位，空 caller 结果不证明仓库没有调用。以下按真实 effect、存储和执行路径复核，而不以 unsafe 关键字数量验收。

## 原五项 task 对账

| 原 task | 本轮独立结论 |
|---|---|
| 1.1 operation effect 与真实 consumer | raw copyin/copyout、custody、mapping 分类成立；AnonymousMemory 的 mapping/lifetime 证明漏项由 R1 接续，不能整体宣告所有消费者已闭合。 |
| 1.2 原 invoke unsafe、pure codec、wire 不变 | 通过。原入口的 # Safety 覆盖活跃初始化 copyin、无冲突 copyout、mapping/custody 后重建引用和失败结果检查；safe 直接调用精准 E0133。 |
| 1.3 原调用与 FnMut owner 接合 | 部分通过。下面列出的私有 scratch、原 unsafe owner-window 与 heap owner 路径可支持其局部调用；独立公开 AnonymousMemory::poll 没有同等证明，R2 OPEN。 |
| 1.4 host、编译拒绝、合法目标与正式门 | 有限通过：54/54 原身份、302/287 host、四个 compile-only 控制和十二个真实 ELF。本轮不运行完整 formal gate，原 profile 停止点是历史声明，当前整代 profile/债务门由原 reconciliation owner 管理。R3/R4 尚需对修复后新源码再验。 |
| 1.5 收据、清理与证明边界 | 本轮独立保存原始失败/成功、同源输入、ELF 与归档读回，并只清理本轮独占副本/缓存。原五个 checkbox 保留为 owner 的历史声明，不能覆盖 R1–R4。 |

## 21 项实现/spec 检查

| 项 | task/合同 | 源码与独立结论 |
|---|---|---|
| NT01 | 1.1–1.2；pure register codec | `TrapCall` 仍为 private KernelCall 与七个 u64 槽；构造/round-trip 检查只验证 wire，不授予语言对象寿命或 kernel authority。pure fixture RC0。 |
| NT02 | 1.2；最低执行入口 | `trap.rs:2093` 是 target-only `pub unsafe fn invoke`，没有新增 public raw executor；safe fixture 的唯一 error 是该 call span 的 E0133。 |
| NT03 | 1.2；copyin/copyout | # Safety 要求 storage 活跃、初始化/可写及无冲突引用，保持到实际访问结束；失败/部分写不等于完整初始化。canonical descriptor 或 permit 不能代替这些前提。 |
| NT04 | 1.2；asm effect/ABI | ecall 仍为 a0–a3 inlateout、a4–a7 input；仅 options(nostack)，未加 nomem/readonly/pure。这里不把显式 caller 输出范围在栈上当作 nostack 缺陷。 |
| NT05 | 1.3；scalar consumers | Clock/Yield/Ready、boot context、等待和标量 handle close 无 caller VA；本轮没有扩大它们到任意 Mapping/Buffer 生命周期操作的安全证明。 |
| NT06 | 1.3；snapshot sources | 栈上编码 descriptor 或私有 CONTROL_BYTES/CONTROL_WORDS 在同步 Snapshot 期间活跃、初始化且没有并行修改；snapshot 持有副本，原 VA 不在后续 Start 被保留。 |
| NT07 | 1.3；Receive/TakeResult | MM、驱动、raw、Identity/Package provider 的 sole-thread UnsafeCell scratch 在 copyout 时没有活跃 Rust slice；成功状态、固定 envelope/有界长度先于解码。 |
| NT08 | 1.3；AuditDrain | Audit checked spool end 与 linker 私有 writable storage 支撑每次固定 record copy，record slice 不跨下一次写入；未用失败 delivery 解析完整记录。 |
| NT09 | 1.3；Entropy | fault-key stack array 在同步 copyin 后才 zeroize；Ordinary control page 只在 successful validated prefix 后读；source/random wait descriptor 生命周期由 snapshot 覆盖。 |
| NT10 | 1.3；driver custody | MapMmio/BindDma 使用活跃 immutable snapshot；DMA/Buffer 转移阶段不保留相关 aperture Rust slice，checked observation 后才建立有效访问。这里只核调用方合同，未重复 guest DMA 实测。 |
| NT11 | 1.3；原 owner-window | assembler catalog/identity/raw、Identity recovery、Credential/Package recovery 的 unsafe 入口继续要求 exact exclusive owner window 和 no references spanning invocation；错误路径不假设 custody 已返回。 |
| NT12 | 1.3；safe acquisition/provider wrappers | fixed profile acquisition 返回 scalar handles 和 checked geometry；不据 arbitrary expected_gva 直接造 slice。provider loop callback 只能由私有状态生成受限操作，没有 public arbitrary TrapCall forwarding。 |
| NT13 | 1.3；AnonymousMemory 控制字节 | Snapshot 编码数组和 TakeResult 本地 initialized byte array 在同步访问期间存活，delivery/envelope/matching reply 验证存在。该局部 copyin/out 事实不能证明外部 payload 生命周期。 |
| NT14 | 1.1/1.3；AnonymousMemory public effect | **P2**：`memory.rs:178` safe poll 内部 unsafe invoke；new 只检 scalar handles/ticks，begin 接受 Decommit/Release，结构字段没有持有 payload/borrow。注释中的 serialized request state 推不出 no borrowed payload references。 |
| NT15 | R1；MM admission | MM 原 provider 按 authenticated sender 分流 Decommit/Release；registry 检 caller 的 reservation 与 range，转换 op7 Decommit。未读取 Rust borrow metadata，Kernel/HS source ownership 只约束 OS 对象/映射。 |
| NT16 | R1；实际 kernel closure | `memory_control_anonymous.rs:1163` 的 Commit 分支调用 `lifecycle.close_live_anonymous_range`，预检后撤 leaf/retained leaf 并关闭 resident attachment；之后保存不可逆 CommitPending。不是只更新 client 标量状态。 |
| NT17 | R1/R2；异步与 unknown | Start 后 provider 可在 client 的后续 poll 之前推进 effect；Wait/Cancel/Close/timeout 不是 mapping 回滚证明。client Poisoned 清理仍保留 pending identity，契约需覆盖整个 uncertainty/quarantine 时段。 |
| NT18 | R1；Release 精确范围 | whole reservation Release 的 kernel preflight 要求 PTE、resident/attachment 已空，不能把它当作隐式 Decommit。它仍属于低层 client 的 effect/lifetime 合同，但 confirmed active-reference counterexample 以 Decommit 因果链为基础。 |
| NT19 | 1.3/R2；NativeHeap 差异 | unsafe new 已要求独占真实 MM stream、wired Ordinary metadata/object 与 payload 分离且无人外部访问/释放。allocator prepare_decommit 拒 live/remote-pending，release 要 empty；pending backing quarantine 阻止提前暴露新 payload。其安全 poll 外观由这些 owner 前提支持，不能推广到另行构造的 client。 |
| NT20 | 1.4/R3；编译观察 | safe raw RC101/E0133；AnonymousMemory safe execution RC0；合法 scalar unsafe RC0；pure codec RC0。全部只编译。借用参数未被接口关联到 reservation 的观察说明缺少证明承载，不证明 request acceptance 或 guest UB。 |
| NT21 | 1.4–1.5/R4；同源与治理 | 原 suite 身份对账、十二个真实 RV64 ELF、SHA manifest/失败日志与自有缓存清理均独立记录；不混入 ABI/profile 容量、MM journal、foreign M1 正文或登录/app-deps 实现。 |

Rust 的引用有效性与别名规则要求活跃引用保持其对应存储有效；精确 alias model 尚有未完全形式化的部分，不把当前 unsafe 注释当作形式化证明。[Rust Reference](https://doc.rust-lang.org/stable/reference/behavior-considered-undefined.html) 与 [asm rules](https://doc.rust-lang.org/stable/reference/inline-assembly.html#rules-for-inline-assembly)支持上述语言义务和默认 asm memory effect 的区别。

## 26 个 Rust 路径的 consumer 对账

下表列的是本次修改路径；周边 admission、allocator 和 kernel closure 也读入同源副本，但不伪称它们是 4b 的生产差异。

| 路径（均在 crates/ 下） | 实际 consumer / owner 边界 |
|---|---|
| runtime-native/src/trap.rs | 原 raw unsafe + pure encoder/decoder；NT01–04。 |
| runtime-native/src/memory.rs | 同步控制字节可证明，公开 mapping effect 无 payload owner；NT13–18，R1–R4。 |
| runtime-native/src/heap.rs | unsafe constructor、私有 client、allocator/quarantine；NT19。 |
| runtime-native/src/bin/contract-probe.rs | 唯一 exact Yield 标量调用；NT05/20。 |
| sos-kernel/src/formal_runtime.rs | 仅 source-order 测试的字符串识别适配；没有以它冒充新 kernel 行为，本轮未重跑全 kernel suites。 |
| system-services/src/bin/process-manager.rs | 原 StartPermit scalar protocol、启动顺序和 terminal stop；本轮 PM7 host，StartPermit 详细独立收据另见上一轮。 |
| system-services/src/bin/memory-manager.rs | 私有 receive/control scratch 与 immutable descriptors；目标 process 的 payload 不在 MM 的 Rust borrow 中，caller 语言义务仍由 client 承担。 |
| system-services/src/bin/block-driver.rs、rng-driver.rs | receive/result scratch、descriptor copyin、受限 device/DMA 操作；NT06/07/10。 |
| system-services/src/bin/entropy.rs | key、control page、source/random request/wait；NT09。 |
| system-services/src/bin/raw-store.rs | 私有 RECEIVE_BYTES/RESULT_BYTES/CONTROL_BYTES，decode 后结束引用再开始下一次 transfer；NT06/07/11。 |
| system-services/src/bin/audit.rs | linker spool checked output range + scalar lifecycle；NT08。 |
| system-services/src/bin/identity.rs、credential.rs | Entry/role/Ready/scalar calls；owner-window recovery 经原 unsafe 入口，失败前不 scrub uncertain window。 |
| system-services/src/bin/package.rs、assembler.rs | wired bootstrap heap 与 bounded execution closures；payload Commit 完成后暴露 allocation，dealloc/borrow 结束后维护与 release。 |
| system-services/src/assembler_catalog.rs、assembler_identity.rs、assembler_raw.rs、assembler_prepare.rs | 原 unsafe exclusive windows，snapshot/terminal close 后才读有界结果；NT11。 |
| system-services/src/identity_raw.rs、identity_runtime.rs | 原 raw owner-window recovery；safe acquisition/provider 固定状态操作；NT11/12。 |
| system-services/src/credential_runtime.rs | acquisition 只返回 handle/checked geometry；unsafe recovery 保留 two-window owner 契约；NT11/12。 |
| system-services/src/package_raw.rs、package_runtime.rs、assembler_runtime.rs | 原 catalog/history/preparation owner-window 与 caller scratch；safe acquisition/provider 不形成任意地址引用；NT11/12。 |

## 实测与没有覆盖的门

| 独立观察 | 结果 |
|---|---|
| runtime-native default lib | 15/15。 |
| shared kernel_abi::tests:: filter | 39/39。 |
| runtime-native c4-memory-import lib | 34/34。 |
| system-services default lib | 207/207。 |
| scriptos-pm bin | 7/7。 |
| test 身份 | 302 executions / 287 `(package,target,name)` 唯一项，0 failed/ignored；15 个 runtime-native 项在两配置各运行一次，原 host54 覆盖 54/54。 |
| 实际 target compile-only | 四个 fixture 预期全部匹配：一个准确 E0133，三个 RC0；Nightly/JSON target/build-std，未执行。 |
| 原 formal codegen/linker 的合法消费者 | 十条独立 release build 命令，十二个 ELF。Package 单独 core,alloc 与 package-verification/LTO，其它 SYSTEM roots core-only/C4，probe 使用原 native contract。 |

构建保全完整 ELF、原 stdout/stderr、每条 argv/env/UTC/RC。它不是完整 formal gate：本轮没有生成 profile、运行 ELF shape/call-depth/architecture-debt checker、签名或 QEMU。实现方已将 profile 对齐作为独立项目，并报告当前债务门 PID 808/800、raw 624/610 尚阻断整代 signed raw；这些数值不被本轮十二个构建通过覆盖，也不在此修正门限。

services 首次冻结缺失 fixture 的 RC101 和补入后的 RC0 都保留。retry/PM 的 wrapper 没有保存真实开始时间，记录 started_utc=null，并仅以日志 mtime 作完成时刻，不补造 UTC。所有产品测试通过后没有重复运行已通过 suites。

独立 archive verifier 首次把实际 libtest 的 `04-system-services-lib-retry` 标签按未重试名字查表，RC1；原 verifier、stderr 和命令说明保留。按真实标签修正后 728 成员全部读回通过，没有改产品、原 test 输出或 suite 数量，也没有为此重跑产品测试。

归档 manifest 读回通过后只移除本轮独占 source、两处 Cargo target 与复制 ELF；保留可独立核验的 archive、原输出和清理字节记录。下一轮先复审 R1–R4 的新实施，再继续其它 task/spec 和真实用户启动闭环；全 OS 审计目标仍持续进行。
