# B1 本地 kernel 编译消费：固定源码独立审计

固定实现为 `13027be5b5d19443a2649ed002ca85fbe970aeec`，实现父提交为 `b2f620b3cc0459c35ad75afe58c9bc30b0004f2f`；本报告的发布父提交是 `6e7f5744f87c81ddcf3ed58965dee89d8b090198`。Root 将该实现的655个 workspace/source/fixture 输入、22,310,342字节冻结到独占目录，独立执行测试与实际 ScriptOS Native 编译。没有修改产品源码。

**本片 `2.3-local-compiler` 可以接受。** 未确认需要返修本片实现的新缺陷：共用 entry、不可变 pre-ELF 输入、原真实性与只读 planner 消费、实际两份 ELF 后置对账以及明确停止 native admission 的边界均与任务相符。B1 2.2/2.3/2.5、真实 NORMAL4 producer、完整机器启动及登录/shell/普通 `/app`、`/deps` 保持开放。

同时确认下一片的原 kernel receipt 身份遗漏：HiveBase 旧 kernel preparation/receipt/hash/Bound 匹配仍未保留完整 M1LocalSourceIdentity。当前原 source getter 和 SoS NotAdmitted 阻断真实 M1，不能称已有 guest 故障；接通 local loan 之前必须补齐。已按原 B1 登记 `2.3-kernel-identity` Pending，没有直接改实现。

## 按 task/spec 核对

| 要求 | 固定实现与独立证据 | 判定 |
|---|---|---|
| source §1.1 / D125：早期本地输入与最终两 ELF 批准无环 | thin M1 bin include 原 emitter 输出；`FormalKernelBootInput::M1Local`只含 epoch、VM kind、roots/grants/memory、placement、stack/table 尺寸，没有最终 kernel revision/pair/full machine/topology digest。生成 source 与实际 ELF 原 producer 的后置检查都已执行 | 满足本片；完整 provisioning driver 仍属 `2.2-local-compile-producer` |
| 复用原正式入口和 ABI | `formal_entry.rs`保留208-byte snapshot、三个完整struct、19条ABI assertions。三个完整balanced `global_asm!`块仅调整搬文件后的 include 相对路径，其余完整参数逐字节相同；relocation、arena commit、fence/SATP/readback与原root publication的次序保留 | 满足；旧正则只截到逗号的检查收据由完整宏比对补足 |
| 原 SingleKernel full policy/None合同继续生效 | C3 thin bin仍从同一 Manifest取完整policy和root输入；`prepare_formal_bootstrap:1079`保留 Some拒绝与完整digest核对。独立原10项bootstrap及新增SingleKernel对照通过；原C3 actual Native ELF构建通过且无M1 include env | 满足本片；本轮不声称重跑C4签名/QEMU全门 |
| 实际本地 source/object/root/尺寸/entry核对在副作用前执行 | `root_policy:123`、`check_presented:166`、`prepare:201`核完整canonical Presented、compiled epoch/VM/workspace、原逐对象与source真实性、固定9/4四对象槽序及kernel索引、root descriptor/digest/dependency、实际stack/table、CSR/PC/SP/range/placement与表容量；复用 `prepare_authenticated_formal_bootstrap:1150`纯planner | 四个新增fixture组与原bootstrap回归通过；fixtures不等于真实签名parent/protected route |
| 只读编译消费不提前准入 | M1合法输入在 `formal_bootstrap.rs:300`返回 `M1NativeNotAdmitted`，不返回Prepared，不暴露PTE arena。内部复用纯planner并丢弃结果不等于向caller授予commit；原entry只对成功返回Prepared执行arena commit | 满足本片；unique local loan/实际原composite/native publisher尚未交付 |
| release优化后仍实际消费输入 | Root从三份实际ELF执行LLVM symbols/readobj/objdump。按symbol地址与size提取完整instruction范围，entry均调用check_presented/prepare，consumer均调用原authenticator/pureplanner；原2-byte terminal selfjump保留a0诊断值 | 满足；a0是debugger观察值，无receipt或授权含义，反汇编不等于guest执行 |
| 同一每侧 source产出实际不同 ELF并对账 | 原emitter生成32,529/15,231B source；依次Native build，每次切换之前按匹配deps binary bytes与rustc `.d` env-dep核copy；两份ELF不同。原 `build_kernel_elf_artifact`得到实际revision/plan/image，再原checker对本地输入做byte-check与drift rejection | 两源、三ELF、两plan/image与peer固定归档逐字节相同；这是合成root画像的编译证据 |
| B1完整机器批准、资源freeze、两VM生命周期与Candidate验收 | 当前无唯一受审阅实际NORMAL4/provisioning→emitter/build→full manifest/source driver；无完整protected physical route/loan/双侧typed terminal/parent release与guest链 | 保持原待办，不以31次测试关闭B1 |

## Root实际复验

最终9条Cargo命令：5个host测试控制、3个Native正向build、1个缺输入负向build。测试是31次执行 / 21个不同crate-qualified名称，不把2项ignored算通过。

| 控制 | 实际结果 |
|---|---|
| SoS `formal-m1` / 原bootstrap+新增local tests | 14 passed / exit0 |
| SoS default / 原bootstrap | 10 passed / exit0 |
| packaging / 普通local-source integration | 5 passed、2 ignored / exit0 |
| 原emitter单独显式执行ignored控制 | 1 passed / exit0 |
| own actual ELF对账单独显式执行ignored控制 | 1 passed / exit0 |
| SYSTEM/normal/C3实际ScriptOS Native release | 3条exit0 |
| M1缺 `SCRIPTOS_M1_LOCAL_KERNEL_PROFILE_RS` | exit101，明确缺编译输入 |

655项仓库输入来自固定13027 Git；Root九条顶层Cargo命令使用locked/offline、jobs2、incremental0、64MiB Rust compiler stack、独占host/cross targets和TMPDIR。原round-trip test内部的临时独立package沿既有 `cargo run --quiet`、offline环境执行并生成自己的lock；它不继承顶层 `--locked`，其瞬时inputs不全部保全。host stable1.98.1，Native nightly-2026-07-20 / 原 `targets/scriptos-rv64.json` / build-std / formal linker / PIC / `jump-tables=no`，完整argv和显式环境记录在附件，没有用none-elf目标替代。没有私钥访问或本轮QEMU。

| 制品 | bytes | Root SHA-256（与peer逐字节相同） |
|---|---|---|
| SYSTEM ELF | 2424776 | `b6753103a5b98cdaaf8ab51375b8ff7b27733df49114cde55f8a5b0890b72659` |
| normal ELF | 2421368 | `ccf8a244ebfbfb0e0e13d6b9d72e909ca022af52d223e88b1e1eed9847d7b683` |
| 原C3 ELF | 2325336 | `6bda5e910233b6df8130fd755f4ce164caf6a6ebd74a41668e2e03720cb2f9aa` |

两份kernel plan各448B，image各26,746,880B（约25.5MiB），不能把raw ELF bytes作为physical resident需求；实际plan/image与后置revision及raw BLAKE3见 `artifacts/kernel-artifacts.tsv`。raw fingerprint与domain-separated object digest分别使用原producer语义。32MiB image window/table256KiB是本片合成fixture的结构容量，未修改正式机器limits/arrays，仍须原资源freeze绑定两份实际kernel image/table/control、roots和启动heap。

两套host bundle fixture epoch13与Native编译fixture epoch5相互独立；它们不构成真实signed source或unique provenance执行链。临时host round-trip package从原test生成并由原Drop删除；本报告不伪称保全其全部瞬时compiler input，也不从相对 `.d` 推导唯一cwd。Root保全655固定repo输入、实际emit source、所列最终控制的raw depfiles/日志/argv、三ELF与两实际pair，以及完整release反汇编；depfiles记录每条命令结束时存在的缓存配置，不能把其中旧配置当本条实际执行。

Root曾出现两项检查器问题，均有原始exit0产品输出和原因记录：`--nocapture`将临时程序输出夹在test名与末尾ok之间，行式parser漏记一个test；Cargo顶层binary `.d`没有rustc env-dep注释。前者只重跑未完成的packaging解析控制，后者改用同bytes匹配的release/deps binary `.d`并保全原SYSTEM build，没有重新切输入或错copy。此前有效14/10控制复用原日志，没有计重复执行。它们不作为产品red test。

## 下一片必须闭合的原kernel身份前置

固定 `crates/hivebase/src/boot_kernel.rs`：`KernelBootstrapMachineProfile:126`/原构造器`:144`只有single SYSTEM physical route；`prepare_kernel_bootstrap:230`只比较完整policy、local长度/digest。`KernelBootstrapReceipt:1420`、构造`:1817`、`receipt_digest:1864`和 `matches_bound:1979`没有M1 tuple；后者只比原attempt/slot/source epoch、local digest、policy/resource/inventory/floor与sequence。

shared wire和原InventoryBound已经保留Some完整M1身份，因此沿旧kernel record直接接M1会丢失VM/logical workspace/outer source/bounds链。原v1 source getter目前拒绝M1Sealed，SoS合法M1也停在NotAdmitted：这是确认的迁移债务，不是已有M1 guest故障，亦非本片13027修改引入的回归。

`2.3-kernel-identity`须从同一authenticated parent/local view与原Manifest/native machine profile保留完整身份，沿原receipt域、matcher和mapper核全等，拒绝Some/None及tuple/physical route串用。它只能先交付数据/只读preparation前置，不能独立设置Borrowed或开放native admission。实际route授权必须来自原approved execution record，不由caller传入tuple或logical workspace值铸造。

原composite下一闭环还包括：同一parent的Unused→Borrowed一次→typed Closed，actual physical workspace/root/VMID route，local map revoke/fence+exact resident+Bound→Frozen或rollback→Failed的联合提交，Unused normal整attempt abort，以及双方合法typed closure和reader/DMA关闭后的parent scrub/free。既有machine operation floor只能提交一次；第二local terminal消费原可信启用事实，不重复提交或删掉原floor校验。retained parent/read-DMA-quiesced允许SYSTEM driver接管须与parent物理释放分开；SYSTEM交PM不等待normal物化。完整NORMAL4 seed/grant composer按B3原边界处理，不复制SYSTEM Package/raw local handles。

本片资源审计 `2.3-resource-startup`独立：旧Package177初始resident+必需heap至少80=257>256、原64KiB allocator/4KiB commit和workspace动态峰值证据不在kernel身份修复中提高limits。真实9/4工件、Catalog/恢复输入批准上界、ordinary余量和全机物理资源均须原唯一provisioning/freeze关闭。

## 可回读证据

peer固定归档逐成员核对通过：702普通成员 / 701 payload，306,574,413 payload字节，无duplicate/unsafe/nonregular/extra/missing；peer228仓库输入（含审计参考文档）对fixed13027回读另列收据；不在655个编译workspace快照中的参考文档另从固定Git读取并保全，不作为compiler inputs。Root独立replay、完整ABI宏比对、实际ELF/后置pair byte equality及最终QA随本报告的[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-local-compiler-fixed-20261006-manifest.json)和[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-local-compiler-fixed-20261006.tar.xz)保全。后续发布和自有Cargo清理收据位于固定归档之外，不能反向改写本次证据。
