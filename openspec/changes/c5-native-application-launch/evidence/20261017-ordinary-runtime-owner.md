# Runtime 物理 owner 校验

2026-10-17，从`a2271067`接续handoff第1项。本片交付只读MC/Life owner校验和
尚未被caller使用的Runtime wrapper。动态scheduler/current/dispatcher、正式D90终端栈、
PM死亡后的inactive动态freeze、完整Native20 producer、资源门、Guest与F1/F2/M1仍开放。

## 原事实与边界

`MemoryControlAuthority::preflight_ordinary_execution_owner`用child原AddressSpace对象
查唯一retained lease，复用Life原Live物理证明，再比较private creator的control对象、
control_epoch、MM process与lifecycle epoch。Active沿`active_fact`核完整事实；Revoking
沿`prepare_d90_revocation(expected,true)`核原历史事实，不要求MM仍Live。
`active_fact`在Revoking仍返回ProviderDead，不能获得新的MC/namespace运行操作。
lease布局、creator identity字段与digest均未改变，没有增加BootGeneration或owner表。

Runtime的`preflight_ordinary_live_runtime_owner`只收Active/Unhealthy阶段的非BootRoot
System child，expected来自原`retained_mm_memory_control_fact`。该入口沿原ledger检查
当前generation的MM Ready/handoff/materialization receipt一致性；不把普通child或已退出
MM送入只收live BootRoot的`terminal_started_root_runtime_facts`。

wrapper目前只有定义。它返回物理lineage，不施加PM barrier、健康可恢复策略或新角色
能力；后续caller仍须证明user execution admission、prospective root loss、ReadyCommitted、
current publication tuple与VM。此片未改这些caller，不能用本结果声称已接通动态恢复。

## 真实 owner 执行

新增`genuine_ordinary_runtime_owner_binds_exact_control_and_retains_revoking_mm_lineage`，
沿原World的MC、assembler/LA、Prepared AS实际IPC Move、typed Permit与StartCommit，
不新建receipt、permit表或影子owner。原24项transfer测试保留。

| 场景 | 实际校验 |
| --- | --- |
| Active | 原lease+Live child+原Active fact成功；原表快照、lease key、Life StartFact、authority用量、pool/leaf容量和MC phase不变。 |
| 错 child | 真实无关BootRoot，以及sequence、AS generation、Process generation、Thread generation、context、seal副本漂移全部拒绝；原不同Building lease也不能认领该child。 |
| 错 expected | 只对原fact副本改变control object generation、control epoch、MM process generation、MM lifecycle epoch、registry或DMA digest；全部只用于拒绝，不安装进任何authority。Active/Revoking均拒绝。 |
| 独立 lineage join | 另一个control由原mint/bind/activate建立，分别使用真实另一World root，或经原pre-activation release/re-mint推进control generation/epoch。移置原journal作为负控，self槽与expected完整一致、Life原child证明成功，仅lease捕获的MM/control不符；Active及真正Revoking都拒绝。还原原journal后原owner仍成功。 |
| 空控制 | 原journal负控移置到Vacant authority时拒绝，不因持有lease就获得MC事实；之后还原同一journal。 |
| 保留物理身份 | 原Permit observation真实Close、LA撤销后仍成功；原MC实际Active→Revoking后仍成功，再由原MM D90确认死亡后仍成功。fresh MC操作仍ProviderDead。 |
| child终止 | 原child D90/Frozen AS后拒绝；原D130/backing Release/ACK、published finalizer和lease退休后仍拒绝，最后沿原completion ACK使Process同槽generation+1复用。 |

World执行的是MC+Life owner机制；它没有真实BootGenerationLedger Ready/handoff组合。
两种异控制实例是有限机制负控，不表示生产可同时存在多个MM。HS backing沿原FakeHS
adapter，不能代签HS、机器policy、Runtime/ledger组合执行、硬件恢复或Guest。

## 同源验证

本机证据根：`target/evidence/m1-20261017/ordinary-runtime-owner-v1/`。
600项公开构建输入在三项最终运行前后相同，仅4项scope source相对`a2271067`改变，
其余596项完全相同。`source-final-v3.json`列出4项文件摘要；公开完整diff为23363 B，
SHA256 `92987117e64f0b8688594a4a6160ad10a352611742bbb32a86e817a9f8b7b70b`。

Host沿`cargo +stable test -p sos-kernel --lib --offline --locked`完整roster，无filter，
formal加`--features formal-m1`。环境保持原32 MiB test stack、jobs2、incremental0、
test debug0，单一Host target。三项结果分别记录，未相加为不同测试总数。

| 运行 | 结果 | receipt SHA256 |
| --- | --- | --- |
| `host-v3` | formal1533pass/0fail/5原ignored/0filtered，28.83秒；actual test executable fresh=false | `1469ca8327da393ba94af9b7b7ac283de2f38e669416bd0c53c9f9c295f7ca33` |
| `host-default-v2` | default1166pass/0fail/4原ignored/0filtered，3.03秒；同一default binary复用fresh=true，harness实际执行 | `64d6b28fe14f170ce406de47c0efce8f7c718920402f06d95f92f4cdf9312be3` |
| `rv64-check-v4` | 生产lib/formal-m1 check RC0，13.54秒，pinned nightly-2026-07-20，offline/locked与原RV64 target、build-std=core,alloc,compiler_builtins、json-target-spec；没有test harness或ELF资源验收 | `e27d8b8d7af539f380ecc15c4f85b3f10dae9ad3b957ae5bb2eb514c3d3942cf` |

最终formal实际测试程序65392032 B，SHA256
`61bf7d7e99043abfde06d1d0da5df7955f04e25e9b5e2a374ef21eb48dd517b9`。
request SHA256为`6f7e24fcaabc9ea2c01be56c5a275f177f7c169b2138cb546c764771d1c2c090`。
日志、实际程序、dep-info与失败历史留在本机，不提交target或密钥。

确认本轮两个Cargo target没有打开文件后，保留72份dep-info、fingerprint、实际RV64
metadata及成功/失败日志与Host程序，删除本轮Host/RV64缓存，移除前allocated合计
389173248 B（约371 MiB）。收据`cache-cleanup-v2/receipt.json`。首次通用进程检查因
另一checkout的Cargo进程停止，未删除任何内容；确认该进程与本轮缓存无关后才清理。

## 失败与历史通过

- `host-v1`：Runtime模块的phase导入受RV64 cfg限制，编译E0425、RC101，无测试程序。
  补直接导入后`host-v2`完整1533pass；它早于lineage join隔离负控，只作为历史通过。
  `host-default-v1`也早于该负控；最终范围以同源v3/default-v2为准。
- `rv64-check-v1`：runner在调用Cargo前NameError，记录`failure.json`，不算编译失败或通过。
- `rv64-check-v2`：PATH选到Homebrew stable rustc，无法接受-Z；没有生产编译证据。
- `rv64-check-v3`：显式锁定nightly rustc/rustdoc后，offline缺rustc-literal-escaper。
  `sysroot-fetch-v1`按原sysroot Cargo.lock锁定fetch RC0，项目及sysroot锁均未改变；
  最终v4保持offline，未通过放宽锁或修改产品绕过失败。

后续按[handoff](../handoff-20261017.md#接手顺序与架构控制点)接第2/3项实际
scheduler/current证明。此片不继承旧SYSTEM/NORMAL profiles的栈/BSS或Guest结论。
