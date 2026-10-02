# FaultDispatchAuthority / PAGER-1 只读证据索引

固定检查 HEAD：`f50664d8d946c263657aaee0145626663c61cffc`。本文映射规范与 task 条款、指定源码的物理声明/生产接线以及现有测试声明。行号是定位索引：函数和测试声明本身不是执行证明；源码不能反向成为架构 authority。没有作架构裁决或缺陷判断，也没有从局部 caller 结果推断全仓缺少调用。

## HEAD 与读取文件 SHA-256

| 输入 | SHA-256 |
|---|---|
| HEAD commit | `f50664d8d946c263657aaee0145626663c61cffc` |
| `crates/sos-kernel/src/fault.rs` | `4949098ea4f8824243ef4c5c8fa3860479e8c0168f1b63fa86a1303bf382db29` |
| `crates/sos-kernel/src/fault_ipc_tests.rs` | `293d5b297fba0d1288e2a1bc869a338f85a1eeee3e0db0a4c94cd4f57b629079` |
| `crates/sos-kernel/src/fault_anonymous_tests.rs` | `cabc6d1d77056fb048f762200678c118aa07417b69a8bf179a7db33f3398f375` |
| `crates/sos-kernel/src/formal_runtime.rs` | `87e0f85c54d8baaea5242ee486de31ad733c36200da4980e148d684f72d37a65` |
| `docs/architecture/kernel/faults-and-interrupts.md` | `19e09d1a7ddbeb6ed614c9940d70121b4b14c408c44c5e931ff45b86ca23482b` |
| `docs/architecture/system-services/memory-service.md` | `5681df668b914208c7c071eddb045d74de41a688e81661f80eeab5e3e795c5d7` |
| `docs/interfaces/kernel-abi/native-abi-v9.1.md` | `a1ff18d8565324dd963b9056e552c928c6c74cce3a8da869716337e052467b82` |
| `docs/interfaces/kernel-abi/native-abi-v10.0.md` | `2e7503e2649a07f8ac6caf3b29f4c2a5ef3ff89e04783b6cdcc9eee9329e03ae` |
| `docs/roadmap/milestones/m1.md` | `92f37d32bc9610c63a5c5eb4e49ff1ee141f0ebc6602e1266f7d12b2789ee5f3` |

## Authority / task 对应

| 权威条款或 task | 条款定位 | 本索引对应的实现面 |
|---|---|---|
| Roadmap M1 PAGER-1 | `m1.md:111` 将 PAGER-1 列为 M1 必需全量 task。该表给出里程碑归属，不单独扩张接口契约。 | 结合下列 fault 架构、Memory Service 与 ABI 条款；不推断 roadmap 未展开内容。 |
| FaultDispatchAuthority、PagerBinding、trusted FaultContext | `memory-service.md:1778-1800`（PagerBinding来源、key 未 arm 不可派发）；`:1816-1841`（activation identity/epoch/D130/pending gate）；`:1837-1856`（per-thread 与 AS pending、readiness 来源）。 | `fault.rs:7442-7455` authority/固定槽；`:7860-7877` one-shot key；`:10382-10445` exact thread binding；`:10538-10756` capture。 |
| View/MappingEpoch 与初始 publish | `memory-service.md:1804-1829`（ServicePager激活、exact binding、next epoch 与 outer authority）；`:1961-2005`（MappingEpoch 不透明回显、typed reply 及安装事务）。 | `fault.rs:8640-8750` initial publish preflight/commit；`:8971-8986` dynamic view preflight；`:9631-9822` dynamic install/revoke commit gates。 |
| 接收、reply capability 与 terminal | `native-abi-v9.1.md:1645-1738` §6.2 定义 FaultReceive/FaultReply wire、copyout revision、epoch/MAC校验及terminal；`memory-service.md:1944-2005` §2.19.7 定义状态机与唯一安装点。 | `fault.rs:10760-11084` delivery/context/commit；`:10936-11329` authenticated reply/terminal/reply/reclaim；formal 接线在下表。 |
| D90 freeze、pager death、D130 reservation | `native-abi-v9.1.md:1725-1734` Cancel/freeze/root-loss 路径；`memory-service.md:1816-1819,1853-1856` pending/D130/frozen/PagerDead 参与 gate；`faults-and-interrupts.md:277-281` freeze、reply、cancel、close 的生命周期约束。 | `fault.rs:8397-8509` D130 owner marker/release；`:10289-10359` freeze/pagerdeath/address-space release；`:9997-10180` D90 prepare/commit。 |
| Native ABI v10 继承 | `native-abi-v10.0.md:9` 明确沿用 v9.1 对应章节，当前 Native revision 改由 10 取代；v10 本地 fault相关段落还列 `:139-147,176-214` 等继承后的 fault/uaccess 约束。 | v9.1 §6.1/§6.2 的条款用作继承基线；本索引不把 ABI 文档内容当成实现证明。 |

## 主题索引（声明 / production consumers / 既有测试）

| 主题 | 源码声明与生产接线 | 既有测试声明（证据层级） |
|---|---|---|
| FaultDispatchAuthority 固定槽、key 状态 | `fault.rs:7442-7455` authority 持 `FaultReplyKeyState`、轮转起点、定长 thread 与 AS arrays；`:7852-7877` boot-key preflight、`arm` 全零拒绝、只允许 Unarmed→Armed。Production boot-key trap接线：`formal_runtime.rs:9068` handler，ABI operation dispatch附近 `:11421`。 | `fault.rs:12941` unarmed bootwired/service gate；`fault_ipc_tests.rs:153` capture preview/竞争无效。Rust host unit fixture；未执行。 |
| Initial view publish 与 exact owner / PagerBinding | `fault.rs:7919,7992` initial views prepare/commit；`:8640-8750` publish preflight/commit；ServicePager publish要求 armed key，并绑定 owner identity、thread generation、view摘要。`formal_runtime.rs` 中 pager activation 外层声明/调用按 boot/runtime路径持 authority（此索引不以局部 caller 列表作全仓结论）。 | `fault.rs:13048,13080,13130,13281,13319,13335` digest、跨lease、重查、owner、epoch/dynamic identity 测试；host state-machine fixtures。 |
| exact thread binding 与一次性 fault key gate | `fault.rs:10382-10445` bind 检查 AddressSpace slot generation、Published ServicePager、armed key、owner `(process,lifecycle_epoch,origin)` 与 Thread generation；`:10538-10557` direct dispatch wrapper。 | `fault.rs:13281,13319,13409` exact owner/generation、epoch与stale registration；host fixtures。 |
| Mapping view、权限、epoch、guard分类 | `fault.rs:7300-7304` view epoch观察；`:8971-9035` dynamic/anonymous view preflight；`:9540-9670` install preflight/commit；`:9670-9822` revoke preflight/commit。`classify_fault` 声明在 `:11403`。 | `fault.rs:13335,13762,13884,13926,13957,14025,14126,14215` 安装身份、malformed/secret/MappingRecord/guard/revoke/classification声明；均host fixture。 |
| Capture slot、pending budget、exact `FaultId` | `fault.rs:10560-10756` `preflight_fault_capture` 校验 supervisor、Thread槽/代际、AS generation/phase、armed key、D130 marker、pager phase、view/max permissions、budget，再由 validate/commit推进 pending 与 FaultWait。 | `fault_ipc_tests.rs:153` preview drop/competing capture；`fault.rs:18626` install permission测试可补充分类边界；host fixture。 |
| Formal trap fault consumer / Running→FaultBlocked | `formal_runtime.rs:6498` 页基址归一化；`:6506-6676` `formal_handle_memory_fault` 采集 trap事实、preflight capture/调度与 wait publication，之后 commit capture、FaultBlocked、readiness及 address-space切换。 | `formal_runtime.rs:16311-16381` fault test helpers及 `fault_block_preserves_exact_pc_and_has_no_wait_id_then_resumes_exact_context`；host runtime fixture，不是硬件陷入执行。 |
| pending delivery轮转与 read-copy-revision-commit | `fault.rs:7451` `next_delivery_slot` 字段注释说明成功接收推进；`:10760-10814` delivery preflight轮转未delivered记录；`:10816-10896` context/MAC；`:11049-11084` validate/commit delivery。`formal_runtime.rs:6782-6859` Receive canonical 参数、编码 envelope、CurrentUserRange copyout body后revision，最后 commit delivered/readiness。 | `fault_ipc_tests.rs:205` stale competing delivery；`:308` available选择；`fault.rs:18727` pager death保留wait；host fixture。未运行 copyout/hardware test。 |
| reply MAC、exact route/epoch 与 one-shot | `fault.rs:10936-10985` `authenticated_reply_context`；`:10987-11047` terminal prepare/commit；`:11085-11329` authorized reply、普通 reply与reclaim入口。`formal_runtime.rs:6863-6928` 读取48-byte request、解析descriptor、调用认证上下文；`:7022-7077` dispatch InstallAnonymous或terminal分支。 | `fault_ipc_tests.rs:229` wire roundtrip认证仅在delivery后且绑定route epoch；`:337` frozen terminal消耗exact pending；host fixture。 |
| Install/Reject/Fail/Cancel terminal与匿名安装 | `fault.rs:11085-11279` install授权reply及terminal结果；`:11280-11329` reclaim；`formal_runtime.rs:6932-7020` `formal_install_anonymous_fault`，`:7096-7208` terminal冻结/commit与返回；`:7000` lifecycle anonymous reply consumer。 | `fault_anonymous_tests.rs:16,353,484,759` backing replay、live drift、frozen exit取消pending、旧reply拒绝；host lifecycle/fault fixtures。未运行。 |
| Freeze、PagerDead 与 AS release gate | `fault.rs:10289-10359` `freeze_address_space`、`pager_died` 保留 pending、`release_address_space` 要 Frozen/pending=0/thread解绑；`:10307-10327` 注释描述 provider death语义。formal terminal consumer见 `formal_runtime.rs:7096-7208`。 | `fault.rs:13450,13479,13525,13610,13749,14158,14180` release/freeze/pagerdeath tests；`fault_anonymous_tests.rs:484,561,718` frozen/pending/range测试；host fixtures。 |
| D130 mutation reservation / release | `fault.rs:8397-8509` exact teardown key、digest、owner count marker commit、validate与release；`:4362-4452` reservation preflight/commit helper；`:9997-10180` D90 freeze/release准备和提交相关入口。 | `fault.rs:13525` D130与thread集合预检；`fault_anonymous_tests.rs:718` D130 pending/range阻挡；host fixtures。 |
| Formal ABI入口及层级边界 | `formal_runtime.rs:6679-6780` current Ready MM endpoint解析/target校验；`:6782-6859` FaultReceive；`:6863-6928` FaultReply读取与认证；`:7022-7208` dispatch与terminal；均标有 target-specific cfg，源码接线定位不等于目标已构建运行。 | `fault_ipc_tests.rs` 中 `#[test]` 为 host authority fixture；`fault_anonymous_tests.rs` 为 host 状态机 fixture；`formal_runtime.rs:16381` 是host runtime fixture。硬件端到端执行记录不在本索引输入内，本轮未运行测试。 |

## 测试证据层级与检索边界

- `fault.rs` 内部测试、`fault_ipc_tests.rs`、`fault_anonymous_tests.rs` 中列出的 `#[test]` 是 Rust host fixture / 状态机测试声明；不证明实际 trap、用户 copyout、硬件切换或目标平台行为已经执行。
- `formal_runtime.rs` 的 fault helpers 与 `#[cfg(target_arch = "riscv64")]` handler 是 production-shaped target 接线声明；`:16381` 是 host fixture测试。该文件另含多个 `include_str!` 源码结构断言（例如 `:11737`、`:15137`、`:15206` 的测试声明）；它们不是状态机或硬件执行证据。本索引没有将 ordinary provider Receive/Reply 的源码字符串断言误列为 Fault IPC 集成测试。
- 本轮未运行 Cargo 或测试。文档契约、函数声明、host fixture 声明、target-specific production接线分别属于不同证据层级。
- 已按 Atlas skill 先 `project(open)`，后对 `fault.rs` 的 capture、`formal_runtime.rs` 的 memory-fault handler、reply-authorized 做 scoped `explore`。查询停在 `focus_call_graph_not_ready`；没有把 pending/unresolved 解释成调用缺席。所有使用的行号均由物理源码 `rg`/`nl` 复核；未运行 Atlas CLI index。

## 范围

读取范围为表列 fault/IPC/anonymous/formal_runtime 源码、指定 architecture/service/ABI文档与 M1 roadmap。没有修改源码、docs、OpenSpec 或 Git；只新增本索引文件。本文提供定位事实，不作缺陷判定、不声称全仓 absence，也不声明 PAGER-1 或 ABI fault路径整体可用。

## 补充：Entropy deposit、MM policy、retained anonymous bridge 与 ABI codec

本补充仍固定原 HEAD `f50664d8d946c263657aaee0145626663c61cffc`；前表9个输入 SHA 已重新复核并保持不变。新增读取文件 SHA-256：

| 新增输入 | SHA-256 |
|---|---|
| `crates/sos-kernel/src/boot_generation_ledger.rs` | `e5ee533089256e5d770497428dd3e2fb1f9f9908798c8e4455b2709908d88bdd` |
| `crates/sos-kernel/src/production_runtime.rs` | `c9d71ef72e8f04db9d10f4fc78f7658de84541728b7914dfefd7c8464c321226` |
| `crates/sos-kernel/src/lifecycle_anonymous.rs` | `e58be5d8174dd45ff7a163240795e169790b0e167fcbd7859893da39a9a9eb32` |
| `crates/sos-kernel/src/lifecycle_anonymous_tests.rs` | `8f611ed06fbdbc5869c9da0800582696f7408c2c251f186026ab6517189e66b5` |
| `crates/system-services/src/bin/memory-manager.rs` | `ee0dba40c1e8871680af214e05ac2526d273e7460df6030ec331b2ce1928a76c` |
| `crates/system-services/src/bin/entropy.rs` | `1f19fe51e996898a9c73f743a26298c117fcb103bcf55d890bd561ba1cfe819f` |
| `crates/system-services/src/mm_registry_anonymous.rs` | `491efa6e618aa7b099542b92aeb2e703f896e775d23cf1946d0df2fa46f3dade` |
| `crates/system-services/src/mm_registry_anonymous_tests.rs` | `e4114eeee8824568514ff332ec39fa67ce5c7fda695fdbc6cf7b615ebb9f61f0` |
| `crates/shared/src/fault_ipc.rs` | `07bfedab43caead8516e61171106ac0de60fc222d4a07cdbebb0aaf7716fbb3c` |
| `crates/runtime-native/src/trap.rs` | `6c954e84021bef639542e3903cace89e1652ae10aa43343b2ee3dad2ed25bb24` |

| 补充主题 | 声明 / production 接线 | 既有测试声明与层级 |
|---|---|---|
| BootGenerationLedger 接受 Entropy key deposit | `boot_generation_ledger.rs:1962-2006` `install_boot_fault_reply_key`：核验当前 Active generation、exact canonical Entropy root与Ready，再做 key-install preflight、同步读入、`arm`，并 volatile 清临时数组。`production_runtime.rs:7777-7803` `dispatch_formal_boot_fault_key_install` 重绑 exact current root、构造 CurrentUserRange permit并复制；`formal_runtime.rs:9068` handler dispatch接线。 | `boot_generation_ledger.rs:9433` `install_boot_fault_reply_key_is_one_shot_and_requires_canonical_entropy_root`、`:9535` `install_boot_fault_reply_key_rejects_bad_reads_without_poisoning_retry`；host ledger fixture。 |
| Production Entropy 生成与同步 deposit | `entropy.rs:495-537` `install_boot_fault_key` 从专用 DRBG 生成 key，调用 `TrapCall::boot_install_fault_reply_key`，成功后置 installed 标记，并在所有返回前清本地 key buffer；未产生输出时回现有 reseed/source recovery分支。 | 此输入范围内未列针对该 service loop 的 fault-key专属测试声明；Ledger与runtime-native相邻 host tests分别见本表上下项。这里不将通用 Entropy 测试推作该生产路径执行证明。 |
| Native current-execution 与 Endpoint FaultReceive/Reply helper | `runtime-native/src/trap.rs:259-305` `endpoint_fault_receive` / `endpoint_fault_reply` 固定 operation、mode、inline、deadline与descriptor形状；`:1324-1329` `boot_install_fault_reply_key` 编码 current-execution 请求。 | `trap.rs:2275` `fault_endpoint_calls_and_results_have_exact_shapes`；`:4355` `boot_fault_reply_key_trap_roundtrips_and_rejects_bad_source`；host codec/request fixture。 |
| Shared Fault IPC codec | `shared/src/fault_ipc.rs:11-17` 固定 envelope/reply尺寸；`:19-60` opaque capability表示与fault identity；`:211-298` `ReceivedFaultEnvelope` validate/encode/decode；`:300-390` ReplyAction/Request六字word编码解码。此层只校验wire形状，不认证live authority（文件头 `:1-5`）。 | `fault_ipc.rs:460,469,520,530,558,600` envelope roundtrip/range/capability binding/owner/action/debug-redaction测试声明；host codec tests。 |
| SYSTEM MM 双来源 Receive policy | `memory-manager.rs:378-483` `receive_system_memory_request` 等待 `ENDPOINT_REQUEST_AVAILABLE | ENDPOINT_FAULT_AVAILABLE`，依据 `fault_first` 轮换尝试 `endpoint_fault_receive` 与 ordinary `endpoint_receive`，分别解码固定 envelope；脚注式 retry/timeout 处理见 `:424-468`。 | 本次新增读取的该 binary 范围列生产函数声明，没有定位到专属 MM binary test；不将其策略本身视为已运行。 |
| SYSTEM MM FaultReply policy | `memory-manager.rs:486-629` `reply_fault`：保留同一 fault reply/epoch、有限deadline；先取 registry target/headroom，按 pending backing/accounting 选择 InstallAnonymous、Fail 或 Reject；snapshot six-word request，调用 fault-reply trap，校验 outcome/detail并在 Install后更新 registry；按状态选择 retry、转 terminal或 fail-stop。 | 专属 MM policy 的声明索引见同一函数；`mm_registry_anonymous_tests.rs` 下方测试验证 registry 两侧投影，不能替代此函数的端到端执行证据。 |
| MM Registry fault target与 installed accounting | `mm_registry_anonymous.rs:220-267` `anonymous_fault_target` 对 Active/NotPresent/Read|Write、origin/charge owner、process/AS generation、lifecycle、mapping与页范围精确匹配已commit anonymous op；`:271-297` accounting-pending/headroom；`:299-334` kernel-confirmed install后增加 resident usage。 | `mm_registry_anonymous_tests.rs:2222` `fault_target_requires_committed_identity_but_keeps_kernel_epoch_opaque`；`:2249` `fault_target_keeps_virtual_identity_across_preserve_states_and_rejects_bad_access`；`:2285` `installed_fault_updates_actual_resident_usage_after_headroom_preflight`；host registry fixtures。 |
| Retained anonymous install bridge | `lifecycle_anonymous.rs:1019-1147` `reply_anonymous_fault_install`：检查 exact StartFact/context，限制匿名私有 RW/NX且已提交的页，定位原 retained slot与 Live root，核对 Reserved view/epoch、page index、origin/charge owner，授权既有 resident并经 `fault.reply_fault_authorized` 提交 `ExistingResident` Install。 | `lifecycle_anonymous_tests.rs:1148-1149` `anonymous_fault_reply_installs_retained_leaf_and_keeps_backing_on_failed_attempt`；host integration fixture（复用实际测试对象/VM authority，不是目标硬件）。 |

### formal fault fixture 名称修正与 Atlas 缓存界限

先执行 `project(open)` 后，对 `crates/sos-kernel/src/lifecycle_anonymous.rs` 做 scoped Atlas search。缓存返回 `reply_anonymous_fault_install` line 525；物理源码声明在 line 1023，故缓存行号已过期，本补充采用 `rg`/`nl` 物理行号。该 Atlas 搜索仅用于定位，不作 absence inference。

原索引 `formal_runtime.rs:16381` 的 fixture 附完整嵌套名：模块 `formal_fault_tests` 起于 `:16308`，测试声明为 `formal_fault_tests::fault_block_preserves_exact_pc_and_has_no_wait_id_then_resumes_exact_context`（`:16380-16382`）。这属于 host runtime fixture，而非 target trap integration。`formal_runtime.rs` 另有 `include_str!` 源码结构断言；它们与此 fixture、fault authority host tests、以及 `#[cfg(target_arch="riscv64")]` production-shaped 接线分属不同证据层。
