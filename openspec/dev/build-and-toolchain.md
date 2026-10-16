# 构建与工具链

## ScriptOS Native RV64 target

`targets/scriptos-rv64.json` 是 SoS kernel 与 Native VU ELF 的唯一 ScriptOS RV64
OS/ISA/codegen target：RV64IMAC、integer `lp64`、PIC、无 std。两类工件只通过不同 linker
script、entry ABI 与 offline admission policy 分型，不复制 target，也不使用
`riscv64gc-unknown-none-elf` 冒充 ScriptOS ABI。当前可复算构建固定
`nightly-2026-07-20 + rust-src + build-std=core,compiler_builtins`；预编译 none-elf sysroot
不是 fallback。

`runtime-native` 只提供 authority-free EntryContract bridge：`_start` 保留 `sp/tp/a0..a2`、
PC-relative 建立 `gp`，把 exact StartupData 解析为有界 `StartupContext`。它不创建 CRT stack、
argv/env shadow、InitialHandleVector 或启动权限。`scriptos-native-contract-probe` 是普通 test
PackageRevision，只证明 Rust custom target → zero-based relocation-free ET_DYN → canonical root
plan/image 的工具链闭环；它不能被 machine manifest 当作 PM/MM 等 SYSTEM root 的替代实现。

> 状态：**当前 POC 构建入口与正式切换纪律**。具体工具链 revision、补丁和 artifact
> 摘要必须从版本控制内的 manifest/构建脚本读取，正文不复制第二份易漂移数值。

## 1. 构建入口与事实来源

当前隔离的 Native18 M1 候选使用 `crates/boot/build-m1-machine.py` 的完整离线 producer：
同一编译前输入批准 SYSTEM九根/NORMAL四根，两 local kernel include、完整 post-ELF Manifest、
source/raw 与原 Native 栈门逐步绑定实际编译收据。M1 workspace 的逻辑驻留配额由
`M1_WORKSPACE_MEMORY_LIMITS` 显式选择4096；旧 C4 `SYSTEM_MEMORY_POLICY` 保留3584，
二者共用原 per-root limits/reserves，物理 arena ceiling 独立验证。不能把测试夹具或旧
`machine::manifest()` 当作 M1批准来源。

`build-c3-*`、`verify-formal-abi.sh` 的十一根全流程及 formal-c3 是原独立构建路径；其
无参 manifest 保持原严格 generated-profile/policy 一致性。tracked C4 profile与历史出口证据
不证明当前 Native18 完整十一根源码/工件已同源重建；这些工具的实际 profile比较、预算和
运行结果须以其自己的新收据判断。M1 Native栈门只复用该脚本的原 ELF/调用图检查函数，
不执行或继承十一根 producer 的运行结论。当前 M1完整 source、HS/栈与Guest仍须实际验收。

实际 M1 caller Host 门使用 `source-caller-host` feature，除完整生成的
`SCRIPTOS_M1_MACHINE_MANIFEST_RS`、`SCRIPTOS_M1_SOURCE_ARTIFACT_DIR` 外，还必须明确传入
`SCRIPTOS_M1_CALLER_GENERATION_SEQUENCE`，值取自原 producer 请求/收据，不能从待校验 source
反推。过滤器用完整模块 `production_runtime::source_factory::tests::caller`，当前共九项，
包含七阶段认证；仅按函数名片段过滤可能漏掉新增门。Host 源/Ready/Reply验证不证明 Guest 执行、
真实 Source birth/provider、mapping/Prepared 或 heap 峰值，相关实际门仍沿原切片分别验收。

- Rust workspace 的 crate 图和 dependency pin 以根 `Cargo.toml`、`Cargo.lock` 与各 crate
  manifest 为准；不得靠开发者机器上的全局默认 toolchain 猜测。
- host 工具与 host tests 使用 rustup stable；SoS formal image、Native probe 与真实 SYSTEM roots
  使用仓库固定的 `nightly-2026-07-20 + rust-src + targets/scriptos-rv64.json + build-std` 契约。
  `riscv64gc-unknown-none-elf` 只可构建独立 HiveBase/boot 机制目标，不能作为 ScriptOS Native VU
  或 SYSTEM root package 输入；旧 unknown-none flat 输出不能冒充正式格式。
- 固件只通过 `crates/boot/build-fw.sh` 构建。该脚本负责固定 upstream commit、toolchain、
  仓库内完整 Cargo.lock、唯一已批准补丁、配置和产物 hash，并以 `--locked` 拒绝解析
  漂移。构建还必须将实际源码树、有效 `CARGO_HOME` 和固定 toolchain 的 `rust-src` 分别
  remap 到稳定路径，避免 host checkout/cache/sysroot 的绝对路径进入固件。只锁
  commit/toolchain 而让上游未跟踪的 Cargo.lock 每次重解不属于可复现构建。
  升级任一项都要重新验证 SRST、timer、delegation、multi-hart、remote fence 和启动
  交接，不能只更新摘要让旧证据继续通过。
- formal SoS kernel 的构建产物是独立的 position-independent Native RV64 image：工具链先生成
  kernel ELF用于链接/审计，bundle builder只允许canonical、无symbol的`R_RISCV_RELATIVE`记录并输出
  page-complete `KernelImageBytes + KernelBootstrapPlan`。formal `_start`在任何Rust前以当前PC推导base，
  先拒绝非零trap/interrupt CSR，再两遍验证/应用这张sealed表；Rust逐项回读live target并生成
  formal-private线性proof后，才允许发布bootstrap root fact或进入Gate 1 runtime。HiveBase不解析ELF也
  不执行relocation，其mapping content摘要只命名pre-entry canonical source image。linker保留的
  `.got[0] = _DYNAMIC`只作为exact-gated inert metadata存在，不能被运行时修正或消费；移除无用dynamic/
  GOT metadata是独立构建整洁项。当前formal kernel唯一link contract同时固定`-z norelro`并让producer
  拒绝`PT_GNU_RELRO`，因为v1尚未实现relocation后`.got` PTE降权；以后必须连同真实降权线性化点一起
  提升loader policy，不能只放宽header。普通SYSTEM root仍必须zero-relocation。该工件不能复用旧固定
  `0x85000000` linker/flat binary，也不能与legacy QEMU binary合成一个runtime-selectable image。
- 正式 SoS kernel 的构建固定 `-C jump-tables=no`（2026-09-07 用户确认），同时对重建的
  core/compiler_builtins 生效。switch/match 分派使用直接分支，减少最终 ELF 栈上界证明的
  间接目标集合；不改变 Native ABI，不推广为普通用户包的代码生成限制。最终 ELF 仍须逐条
  分类控制转移，未证明的间接调用与递归继续拒绝，不能仅凭编译选项宣称栈门通过。
  此变化会改变代码大小、路径和 frame，必须重新测量，既有栈数值不能沿用。
- BootServiceSet root 同样先由正式 ScriptOS Native RV64 target 生成PIE，再由host-only root
  producer变成canonical `RootImagePlan + RootImageBytes`。kernel与root共用ELF load-segment安全校验，
  但root另受当前Startup/Loader revision、non-executable stack与root mapping ceiling约束。底层
  `build_root_elf_artifact` 只物化调用方已经选定的package/image/stack事实，不选择
  SYSTEM root roster、workspace、grant或签名；它不对外提供允许手填package digest的
  SYSTEM-root CLI。旧`sos-services` fixed-address/legacy ABI工件不得冒充该输入。
- 单个 ordinary SYSTEM root 的开发/审计入口是`cargo run -p packaging --bin build-system-root-artifact --
  --elf <root.elf> --plan <root.plan> --image <root.image> --provenance <root.provenance>
  --root-image-object <bundle-index>
  --stack-bytes <page-multiple> --system-root-contract <pm-v1.1/...>
  --compiler-contract <exact-rustc-vV> --target-spec <target.json>
  --cargo-contract <exact-build-std-args> --codegen-contract <exact-rustflags>
  --linker-script <linker.ld> --source-revision-digest <64-hex>
  --source-content-digest <64-hex> --build-environment-digest <64-hex>
  --builder-identity <64-hex> --provenance-trust-policy-epoch <nonzero-u64>
  --provenance-signing-key <Ed25519-PKCS8.der>`。root contract来自shared
  canonical vocabulary，不接受外部Entry/Ready digest；producer从raw ELF、canonical Native runtime
  semantic profile与固定为空的canonical dependency requirements派生SYSTEM Root PackageRevision v2；
  当前loader policy拒绝runtime import/relocation，旧`--dependency-binding`不再接受，也没有兼容alias。
  StartAfter/exact root closure由BootGeneration固定，不属于package identity；实际构建契约只进入detached、
  signed provenance。当前generic selector为`pm-v1.1`、`mm-v4.1`、`block-v1.1`、`rng-v1.1`与`raw-store-v1.1`；旧`mm-v2.1/mm-v3.1`不会被parser接受。
  Entropy不经generic `build-system-root-artifact`的contract selector；它的专用complete producer从
  `scriptos-entropy` ELF中验证三块命名secret/control writable `PT_LOAD`，形成包含
  PackageRevision、RootImagePlan/Image、ExecutionContext、InitialHandlePlan和signed BuildProvenance的完整
  artifact。production binary校验EntryContract/BootContext，经SYSTEM MM获得source bulk window，
  以canonical digest报告`Ready(Unseeded)`后进入source/reseed与Random provider loop。单独的root
  artifact或selector证据本身不授予generation authority；当前C3/C4 phase状态以原phase游标与出口复核为准。
  `block-v1.1`额外要求由`crates/runtime-native/driver-linker.ld`声明的唯一8KiB、无file bytes、RW+NX
  `PT_LOAD`，且全局绝对符号`__scriptos_driver_dma_start`必须恰好等于该mapping起点；producer据此导出
  `driver_dma_mapping_index`，拒绝缺失、尺寸漂移或第二个同形mapping。这个符号只服务离线构建，不进入
  StartupData或运行时ABI。`scriptos-pm` 与 `scriptos-mm` 都是 relocation-free、zero-entry
  ET_DYN；MM 的最大 closed-world import stream 直接形成其 BootWired `.bss` capacity，不依赖 heap。
  这个单root工具不选择closed-world roster，也不会把固定十根、A/B workspace
  或测试拓扑写成实现前提。其三个输出均使用`create_new + sync_all`且写失败会
  删除本次已创建的前序输出，不覆盖既有文件。三个任意路径不存在跨文件系统事务，因此这只是
  no-clobber/failure-atomic builder边界，不是可发布的BootGeneration；C3 exact-six builder会
  同时消费并重验plan/image object digest，artifact producer对detached provenance做exact
  payload/signature自一致验证。这不等于policy-selected trust admission；C4 provenance roster/epoch
  仍由独立schema gate定义。不能观察到其中一个就授予任何authority。
- 当前 machine profile 与 raw-image host 入口仍沿用 `build-c3-*` 名称；两者按当前代码处理完整
  C4 十一根。`build-c3-profile-source` 从 exact `PM/MM/Audit/block/rng/raw-store/Entropy/Package/Identity/Credential/assembler`
  ELF 与锁定 build/provenance 输入构造 artifacts，经 C4 profile checker/emitter 生成 typed source。
  `build-c3-raw-image` 不接受外部bundle/manifest/profile；它在同一host进程内重建相同十一根，
  从formal kernel ELF形成kernel plan/image object `44/45`，组装并回读exact `11 roots / 12 dependencies /
  46 objects`，然后才读取外部boot signing key并发布raw image。boot key与十一根provenance
  key-id必须角色分离。相对输出必须同步当前目录；hard-link已建立后若发布与回滚
  都无法确认持久化，builder返回`PublishIndeterminate`，调用方必须隔离并核验exact输出路径，
  不得盲目重试。2026-09-30 的一个 formal prefix 执行曾因该环境变量未设置而停在签名 raw 门
  [历史记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/namespace-identity-20261003/plan-state-input.md)；
  这只描述该次窗口。当前 signed raw、十一根 Ready、CryptoReady、同盘重启及故障资源闭包的原始验收
  见[C4 出口复核](../changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)，不由该历史观察否定。
  本指南不表示因此前置证据重跑或扩大C4。用户登录、shell与普通应用启动仍由C5及后续phase验收。
- `crates/boot/run.sh` 是当前 POC 的 QEMU 装配/运行入口，不是目标 boot authority。正式
  cutover 后，boot image、Package Store、AssemblyRevision 和 StartCommit 必须取代其中的
  QEMU loader、固定地址和模式字节装配。

构建脚本必须从自身位置或仓库根解析相对路径，不能写死某个开发者的绝对 workspace 路径。
依赖网络获取的工具链或源码要固定 revision，并在离线缺失时结构化失败；禁止静默选择系统中
“差不多”的版本。

## 2. QEMU 与运行资源

当前网络 helper 使用固定 socket 资源，因此同一工作树内的相关 QEMU 验证默认串行。每次
运行必须记录自己启动的 QEMU/helper pid、镜像、日志、端口与退出码，并只清理自己拥有的
进程。新脚本不得依靠宽泛 `pkill -f` 终止同机其他任务；并行化前先把端口和 artifact 按
run id 隔离。

`run.sh interactive` 的 stdin 是真实交互输入；自动注入由独立 harness 在检测到公开 ready
条件后进行。固定 sleep 只能作为有界超时保护，不能承担“系统应该已经启动”的正确性判断。
现有以提示符和固定输出文件驱动的脚本属于 POC 债务，TERM-1/TEST-1 应迁到 typed ready
event、独立 test AssemblyRevision 和每轮独立 artifact。

## 3. 已知 POC 故障类别

以下事实解释旧测试为何需要归一化或重试，但不构成正式系统的免责项：

- VU/B 证据行可能被时间片切分；测试只能重组同一次运行的原始字节流，不能删除或重排事件；
- demo network 曾出现 IPC 队列消息损坏，属于待修实现故障，不得永久标成“环境 flake”；
- 宿主高负载会放大打印中段和时间片边界问题；如果它改变协议结果或顺序，就应按真实并发
  bug 处理；
- trap privilege/vsepc、timer delegation、entry 保存次序和 workspace clone/RAM-disk 布局
  曾经产生确定性故障；相关目标不变量现在分别由 trap、scheduler、boot 与 storage 章节
  直接规定，不能通过保留旧日志锚点继续约束新实现。

重试、判定和证据保全的权威规则见 [`testing.md`](testing.md)。执行窗口与一次切换里程碑见
[`roadmap/milestones/closed-world-cutover.md`](../changes/poc-to-target-cutover/milestones/closed-world-cutover.md)。
