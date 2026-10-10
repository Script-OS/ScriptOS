# Native host 加载路径逐项审计（2026-10-03）

审计输入 HEAD：`f5bb246d315e108e68e552dcab0680ec1566836f`。当前 C4 exit 已达，唯一 ActiveBatch 是 C5 设计门；本轮没有修改 Rust、规范正文、wire、fixture 或启动产物，没有运行 QEMU。

## 1. 范围和判定

按 task 4.2 的 Native 内容、符号与 host 装配子要求，以及 NATIVE-1/ASM-1 尚未完成的运行期要求，依次检查 `native-symbol-requirements-v1.0`、`native-load-recipe-v1.0`、Native notes/profile、source-bound host LoadPlan 和 `/app`/`/deps` 静态 namespace。`packaging` 重导出 `package_native_core`，parser 的物理源在 `crates/package-native-core/src/`；不能按公共模块名误判源码缺失。

确认三个修正项目，均先交付 OpenSpec 提案：

| 项目 | 可复现问题及影响 | 立项 |
| --- | --- | --- |
| F1：版本链范围文字错误 | symbol 接口要求 aux 不越过下一 header；实际 LLVM 两 import fixture 的布局为 H0,H1,A0,A1，当前 parser/正例接受，已采用的多 import 设计及标准结构也允许。照接口重写 parser 会错误拒绝该输入。 | [native-version-chain-contract](../../native-version-chain-contract/proposal.md) |
| F2：当前 Native 接口事实过期 | notes offset 72/profile 正文仍写 Kernel ABI 7，当前 v10.0、codec、requirement 正文与 16 份真实 ELF note 均为 10；symbol/recipe 尾段还把已完成的 host task 4.2 写成当前未完成。依旧文字生成的 note 会被拒绝，旧状态会误导切片。 | [native-interface-state-reconciliation](../../native-interface-state-reconciliation/proposal.md) |
| F3：当前 C4 kernel 栈预算文字过期 | Native recipe/plan 当前段仍写 Thread/idle 256KiB、runtime 240KiB+16KiB；已批准的 C4/source/gate 与正常正式 ELF 均为 512KiB/496KiB/16KiB，且 Native VU 栈独立。旧当前文字会制造错误超限判断。 | [kernel-stack-fact-reconciliation](../../kernel-stack-fact-reconciliation/proposal.md) |

F1 的修正根据 [LSB §10.7.3–4](https://refspecs.linuxfoundation.org/LSB_5.0.0/LSB-Core-generic/LSB-Core-generic/symversion.html)：header 的 next 定位下一 header，aux 字段指向对应 auxiliary 记录；该页面同时描述 header 数组后可跟 auxiliary 数组。此含义已记录在 [本仓多 import 设计](../native-code-closure-design.md#验收)，不因实现存在而反向修改架构。

本轮未确认新的 Rust 实现缺陷。这个结论只覆盖下面列出的审阅路径，不等于全 OS、全部 hostile ELF 或普通应用运行已验收。三个 proposal 的修正任务仍未实施。

## 2. 动态符号规范逐项核对

物理实现：`crates/package-native-core/src/native_dynamic.rs`；现有测试：`crates/packaging/tests/native_dynamic.rs`。本轮完整运行该集成测试，RC=0，8 passed。测试通过是列出的样本证据，不证明全部可能输入。

| 规范条款 | 实现检查及本轮结论 |
| --- | --- |
| 不依赖 section，动态指针唯一完整 file-backed LOAD | `DynamicSymbols::parse`、`Image::at`：LOAD 文件/地址 checked 范围，PT_DYNAMIC 唯一且文件 offset 与 VA 转换一致；完整范围和部分 overlap 都检查。sectionless 正例与 pointer/alias/truncation 负例通过。 |
| DT_NULL 及动态表容量、singleton、DT_NEEDED ordinal | 表至多 4096 项，终止后全零；NEEDED 按出现顺序、至多 64、名字唯一；其它 tag 不在符号阶段签发 loader 支持。未发现与该条款冲突。 |
| DT_HASH、dynsym、字符串表 | nbucket/nchain 1–4096，索引在 nchain 内，SYMENT=24、symbol[0] 全零；字符串表首尾 NUL、容量 1MiB、所读名字非空且至多 256。此阶段直接比对名字，不把 hash 索引检查当作完整查找链语义证明。 |
| VERSYM 与 VERNEED/VERDEF 对数关系 | pair/count 校验，版本链出现时必须 VERSYM，symbol[0] version=0；计数和 index/hash/flag 负例通过。 |
| header/aux 地址与全局重叠 | `read_versions` 分别按 header/aux 的 offset/count 定位；完整范围经 `Image::at`，前向/4-byte 对齐及链终止核对。两类链的范围统一排序拒绝 overlap。**F1：接口的“下一 record 边界”约束与此已采用语义冲突。** |
| VERNEED 精确 direct needed 归属 | vn_file 精确匹配当前 NEEDED 原始名，每 ordinal 至多一条；不得以 SONAME 或全进程搜索补齐。 |
| 版本名/hash/index/flag | 标准 ELF hash 核对；版本 index 唯一；保留 BASE/index1、普通 index≥2；weak/unknown flags 和 hidden requirement index 拒绝。VERDEF parent aux 不参与模糊版本匹配。 |
| 跨包 imports 类别 | undefined 必须 GLOBAL/default/value0/显式非隐藏版本；FUNC size0，OBJECT/TLS 非零；保留原 dynsym index 与唯一 direct ordinal。weak/unversioned/type/size 负例通过。 |
| 跨包 exports 类别 | 具有 VERDEF 的 GLOBAL、DEFAULT/PROTECTED、支持 type、非保留 section index；非函数 size 非零。STV_HIDDEN 与 VERSYM_HIDDEN 不混用；非默认版本仍匹配精确引用。 |
| 重复键拒绝与 canonical projection | imports 按 ordinal/name/version、exports 按 name/version排序后拒绝重复；slot 投影不含局部 dynsym/version index、provider/address，按名字/版本/type/声明 size 编码；独立 preimage 与 note 摘要测试通过。 |
| imports note 联合检查 | `NativeElfDeclarations::check_dynamic_symbols` 使用自身 raw/notes；count 和每 ordinal 摘要精确核对，不能混入另一 ELF 的 note。 |
| direct provider 显式符号核对 | `check_provider_symbols` 只比指定 provider 的 name/version/type/size；完整 ABI、原始对象 self/profile/provenance、exact assembly 和 runtime authority 分别核对。两真实 provider 及 sectionless 样本通过。 |

实际 `e.elf` 的版本链 file offset（十进制、右端不含）：H0 `[1384,1400)`，H1 `[1400,1416)`，A0 `[1416,1432)`，A1 `[1432,1448)`；H0 的 next=16、aux=32，H1 的 next=0、aux=32。H0 的 aux 超过 H1 地址但不重叠任何 header/aux。真实 sectionless 变体及把相同四记录改为 H0,A0,H1,A1 的现有正例一起被解析。

## 3. Load recipe 与完整 host plan

下表是对实际实现的静态核对；本轮没有重复执行 recipe/完整 closure 测试，既有正式 C4 验收见 [最终复核](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。

| 规范/任务要求 | 实现路径及证据边界 |
| --- | --- |
| LOAD 权限/几何/页重叠 | `native_load::NativeLoadRecipe::parse`：只允许 R/RX/RW、filesz≤memsz、checked file/VA 范围、至少页大小的 power-of-two alignment与 congruence，排序后的页范围拒绝 overlap。 |
| stack、RELRO 与 entry | 恰好一个 RW/zero GNU_STACK；RELRO 必须是某 RW LOAD 的完整文件对应前缀并页对齐结束；PIE entry 偶地址且至少 2 bytes file-backed RX，其余 entry0。输出 flags 只是请求，未安装页表。 |
| eager tag 与 relocation table | `check_tags` 拒绝未支持加载行为；NOW/PIE flags、RELA/JMPREL 的成对字段、24-byte record、合计≤4096、文件与虚拟范围、RELACOUNT 前缀逐项核对。 |
| 三类写入与 GOT.PLT | RELATIVE 非负 self 段内/one-past；64 为 FUNC addend0 或 OBJECT 0..size；JUMP_SLOT 是 FUNC/0、目标在 RELRO 的完整 GOT.PLT slot。所有 8-byte 写入须 aligned、完整 RW，目标唯一。 |
| provider/自身 symbol 定义范围 | 按原 dynsym index 和 NEEDED ordinal 精确绑定，之后核真实 definition；FUNC 至少 2 bytes file-backed RX，OBJECT 非空实际段范围，NoTls 拒绝 TLS。未把解析出的声明当作代码行为证明。 |
| failure atomicity | recipe `materialize` 在清零/copy/write 前检查容量、全部 placement、provider 与写入地址值；之后才写。BSS/间隙清零，输出尾部保留。是宿主 buffer，不是 guest MM seal。 |
| exact checked graph 与多 member/环 | `packaging::native_load_plan::NativeLoadPlan::check` 从当前 checked deployment 读取成员；所有 recipes 先存在，再由 imports note slot→code edge→NEEDED ordinal 派生 provider，无递归占位构造。 |
| source-bound projection 与 placement | plan 带 source/target/related/namespace/code 和每 member ABI/geometry/bindings；whole-closure materialize 完整 preflight alignment、checked base+image end、不同成员页范围不重叠后写输出。digest 是派生缓存身份，不是 authority。 |

## 4. `/app` 与 `/deps` 路径

| 架构条款 | 当前静态实现与剩余门 |
| --- | --- |
| `/app` 指向当前实例完整 immutable self | `dependency_bindings::content_mounts` 先从 checked root package 派生 `/app`，不从全局路径查包。描述不安装 runtime namespace。 |
| `/deps` 仅直接声明 Content provider 的 exports | 只遍历 consumer=root 的 Content bindings，缺省 optional 跳过，provider 已 checked；导出对象 mask 与本 consumer alias 形成路径，保留所导出 Object 类型。 |
| Service/transitive provider 不暴露文件树 | 静态 mount derivation 不遍历传递 provider 或 Service edges；不因 RuntimeCode 图存在而扩大文件视图。读包 bytes 不授权执行。 |
| 来源、grant 与 projection 必须匹配同一图 | `namespace_bindings` 核对 typed owner/recipient/rights、数量、排序/重复和 namespace 重叠；initial source 对照 exact deployment 与同一 graph 重建 content，namespace projection 有由字段上限推导的容量。未确认所谓“projection 无界”问题。 |
| runtime 可访问与可启动 | 当前上述结构都是静态检查结果；真实 VFS Namespace/Directory/File handles、ordinary MM 安装/seal、StartCommit 初始能力、登录/terminal/shell 尚待 C5。不能把 host mount 列表当 `/app`/`/deps` 已可运行。 |

## 5. 当前 revision 与证据同步反例

权威 `docs/interfaces/kernel-abi/native-abi-v10.0.md` 固定 exact KernelABIRevision=10；`shared::kernel_abi::KERNEL_ABI_REVISION=10`。`shared::native_notes::AbiNote::validate` 拒绝其它 revision，`shared::native_profile::ABI_REQUIREMENT` 完整正文含 `kernel-abi=10; trap-class=1; startup-abi=2`。对 native-content 的 6 个 ELF 与 native-closure 的 10 个 ELF，只从 PT_NOTE 读取原始 note，全部得到 `(kernel,trap,startup)=(10,1,2)`、`SOS.RV64.ABI.v2\0`。

冲突文字：`native-notes-v1.0.md` offset 72 表仍为“当前7”；`native-semantic-profile-v1.0.md` 仍为 `KernelABIRevision=7` 并将“本次 hard cut”写作 v7.1。这是当前事实不同步，不是增加旧 ABI 支持的理由。

另外，symbol/recipe 的“tasks 4.2保持未完成/继续开放”和其 host corpus 剩余清单是旧 checkpoint。当前 umbrella 4.2 已勾选；C4 最终正式门、合法 host closure 与未封装载计划证据已存在。当前真正未闭合的是用户运行期，不应重做已通过 host gate，也不得删掉 MM/ordinary launch/VFS/auth 等剩余门。F2 提案按此分层修正文档。

F3 另外核对了 `formal_runtime.rs` 的 cfg 分档：非 `c4-memory-import` 为 256KiB，C4 为 512KiB，kernel Thread/idle 使用同一大小，Native VU/bootstrap 栈独立。`verify-formal-abi.sh` 要求 ABS anchors `524288:507904`、non-IPC reserve `16384`；直接读取 C4 最终 types/normal ELF 得到 `0x80000/0x7c000/0x4000`。已批准预算见 plan 的“2026-09-08栈预算裁决，2026-09-13更新”及临时 §264，原 C4 最终正式门已覆盖。误写的现在时位于 recipe GNU_STACK 段与 plan §2 当前范围段；[原 ELF/源码 SHA、命令与 anchor 结果](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-20261003/stack-budget-facts.json)另行保全，不把此只读查询称为一次新的正式构建或 QEMU。

## 6. 验证与保全

完整 [测试记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-20261003/command.txt)、[stdout](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-20261003/stdout.log)、[stderr](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-20261003/stderr.log)、输入 SHA/HEAD/工具版本与起止时间均在同目录。唯一编译 warning 是既有 `package_recovery.rs:202` dead_code，不把 warning 当本轮新缺陷。8 个测试结果逐项保留，无 ignore/filter；独占 Cargo target 峰值 348M，已清理并核验不存在。

[只读 fixture 提取脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-20261003/inspect-native-fixtures.py) 和 [原始字段结果](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-20261003/native-fixture-facts.json) 保留全部 16 份 ELF SHA 与 note 字段，以及两份 e 的版本结构。其作用是展示具体反例 bytes，不是另一份生产 ELF validator 或完整 Native gate。

最终 [证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-20261003/manifest.json) 校验各保全文件长度/SHA及其对应当前源码/fixture。C5 的 durable Audit/self-accounting 裁决、D130 ordinary live-owner、认证/admission 与首个用户执行仍沿既有门处理；本轮不修改这些设计或当前状态。
