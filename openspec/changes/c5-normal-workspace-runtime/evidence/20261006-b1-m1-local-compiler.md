# B1 2.3-local-compiler：原正式 SoS entry 的本地编译输入消费

## 本片交付

已先在 `tasks.md` 登记 Pending，再实现；固定父提交为 `b2f620b3cc0459c35ad75afe58c9bc30b0004f2f`。只关闭 `2.3-local-compiler` 的编译与只读消费片。B1 2.2/2.3/2.5 和完整 M1 保持开放。

原正式 bin 的 entry、208-byte snapshot ABI、root fact 布局、assembly 参数、relocation、PTE publication 和 runtime body 提取到 `formal_entry.rs`，两个 thin bin 只给出一种不可变 `FormalKernelBootInput`。C3 保留同一 manifest 的 full machine policy/None；M1 `formal-m1` 强制 C4 memory import，经编译期 include 消费原 emitter 的本地 source。M1 输入仅含 epoch、VM kind、logical workspace/root/grant/memory、placement、stack/table 尺寸，不接最终 ELF revision/pair 或全机/topology digest，没有 runtime wire selector、registry 或第二 owner。

M1 在暴露 source window 前核 canonical SourcePresented、compiled epoch、Some identity 的 VM/workspace；之后复用原逐对象 hash 和完整本地 source digest 真实性校验，核 compiled root set/dependencies/digests 与固定四对象顺序、kernel indices/stack/table 尺寸，再进入原 effect-free bootstrap planner 核实际 plan/image、寄存器/CSR、PC/SP、placement、range 和表容量。合法输入仍返回 `M1NativeNotAdmitted`，Prepared 不返回，不能进行 PTE commit。原 SingleKernel 的 Some gate/full digest 比较保留。完整 root 语义 admission 及 protected route/loan/原联合 owner 尚未接线。

原 `formal_entry_fail` 终止循环的 `a0` 保留具体拒绝诊断；这是 debugger 观察值，不是 receipt、准入或第二个状态协议。实际 release ELF 的 entry 调用和完整 consumer/pure planner 反汇编保全，避免“所有失败同一分支”优化掉本地核对。

## 实际控制

| 控制 | 结果 |
|---|---|
| SoS `--features formal-m1` 原 bootstrap 与新增 local tests | 14 passed |
| SoS default 原 bootstrap | 10 passed |
| packaging `m1_local_kernel_source --include-ignored` | 7 passed |
| 实际 SYSTEM/normal/C3 ScriptOS Native release ELF build | 3 项 exit 0 |
| M1 bin 缺 `SCRIPTOS_M1_LOCAL_KERNEL_PROFILE_RS` | exit 101，明确编译输入缺失 |

共 **31 executions / 21 distinct crate+test names**，最终三个测试控制与三个正向 Native build 均 exit 0。locked/offline、独立 host/cross target、jobs2、incremental0、64MiB Rust compiler stack；host stable 1.98.1，Native nightly-2026-07-20、`targets/scriptos-rv64.json`、`json-target-spec`/build-std、原 formal linker/PIC/`jump-tables=no`，没有以 none-elf 代替实际 ScriptOS Native。

新增 host fixtures 经原 encoders 构造 canonical 9/4 local bundle，检验合法两侧停在 NotAdmitted，具体拒绝 VM/workspace/epoch/SomeNone、compiled descriptor 与实际 payload hash、kernel stack、CSR、PC、placement 及保留每根 object bytes/digests 的非 canonical slot 重排。SingleKernel 的 full-policy、None、Some 和 epoch 控制独立核对。host bundle fixture 的 epoch13 与 Native compile fixture 的 epoch5 是两层测试输入，不能合称真实 private provenance/运行链。

## 两份实际 ELF 与后置对账

先用原 emitter 输出合成 9/4 source，再按每侧 source 单独 build 并在切换输入前保留实际 ELF；copy guard 以匹配 binary 的 `.d` 中 `env-dep` 核实际输入阶段，最终 test 明确拒绝两份 ELF 相同。随后原 `build_kernel_elf_artifact` 从真实 ELF 派生 revision、plan、image，将实际三 digest 放入完整 local approval profile，再原 regenerate/checker 逐字节复核早期输入；拒绝 VM、epoch、placement、stack/table、root/grant/memory 漂移。实际 mapping span 核 compiled window，不仅核 source 文本。

| 项目 | SYSTEM | normal |
|---|---|---|
| source bytes | 32529 | 15231 |
| source SHA-256 | `767e3564177d45faabe116c1374feec97a9f75574cf5c299263520c2f652dd0c` | `c5e42b8b4b0ed44a621745e3cae94c697c23c23ba5783a1c943d600a903d2c3b` |
| actual ELF bytes | 2424776 | 2421368 |
| actual ELF SHA-256 | `b6753103a5b98cdaaf8ab51375b8ff7b27733df49114cde55f8a5b0890b72659` | `ccf8a244ebfbfb0e0e13d6b9d72e909ca022af52d223e88b1e1eed9847d7b683` |
| plan bytes | 448 | 448 |
| image bytes | 26746880 | 26746880 |

实际 kernel revision 与 raw BLAKE3 文件指纹见 archive `artifacts/kernel-artifacts.tsv`；raw 文件 hash 不代替 object digest 或批准。`kernels/` 保留三 actual ELF，`artifacts/` 保留 M1 实际 pair；entry address/size 与 calls 在 `native-consumer-facts.json`、对应 symbol/反汇编及 entry excerpt。C3 actual ELF SHA-256 `6bda5e910233b6df8130fd755f4ce164caf6a6ebd74a41668e2e03720cb2f9aa`。

实际 image 约25.5MiB，故本片合成 fixture image window 改为32MiB、table256KiB（table placement window512KiB）并核实际 fit；没有改变正式 machine budgets/limits/arrays，也不称动态资源freeze。

## 证据、排除控制与审计债务

Archive `20261006-b1-m1-local-compiler.tar.xz`，**23910752 bytes / SHA-256 `2cf10e166d3543f814cccd1bbf3cf3377339aefaa88b88ee8c0eba7ee2316346`**；702 普通成员 / 701 payload files，所有 archive bytes 与 manifest hash 已回读相等。包含 228 repository inputs（15425917B）、275 raw `.d`、943 外部 hash-only facts、8 retained generated inputs，missing0；未改 compiler source 精确 join 固定父提交，owned source 以最终 commit 逐项回读。Rust `.d` 的临时 package 相对 source 路径没有编码 cwd；保留所有合法独立 workspace candidate，并核 candidate bytes/hash 全等，详见 `depfile-source-resolution.json`，不伪称唯一 cwd。父 OpenSpec Pending 快照、设计草案、CLI argv/controlled env/exit、工具版本/hash、原 source QA、最终 scope boundary 均保留。

所有开发期日志保留但排除最终计数：VM negative 的错误 image index/错 expected error、缺/重复 std/fixture 变量与非法 registers、payload 先被原 object authenticator 拒绝、旧合成 capacity 假设及外部 `/private/tmp/Cargo.toml` 干扰（临时 package 已独立 `[workspace]`）；曾在切到 NORMAL 后再次 copy SYSTEM，最终重新 build SYSTEM 并以 env-dep guard 和 distinct-ELF test 防止同错。上述不称产品 red test，也不把早期 binary 与最终 source join。

独立 source QA 确认 consumer/共用 ABI 未见缺口，并指出**唯一 provisioning→emitter/build/完整批准 driver 缺失**；已拆成原 B1 `2.2-local-compile-producer` Pending，而非由 env 路径补出批准。实际 NORMAL4 composer、root/provenance、完整签名 source、HiveBase final pair approval、physical WorkspaceResourceIdentity/VMID route、唯一 local loan、双 VM execution/resident/inventory/map terminal、Unused abort、parent release、guest 均未完成。review 线程的 `2.3-resource-startup` 精化独立登记 Pending，其三个独占 audit/evidence files 不纳入本片提交。仅保存合成 compile/read-only 证据，不关闭完整 B1。

磁盘：证据回读并 snapshot 后清理本轮自有两个 Cargo target；保留该 archive 和必要 evidence，未删除其他 agent 产物。
