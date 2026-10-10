# B3：受保护的两侧实例绑定（2026-10-07）

## 本片范围

承接 `19632978` 的 OwnCall request codec，完成原 B3 3.1.2 的 paired instance 查询和原 producer/consumer 调用接线。原 HiveBase `BootPrivateHandoffOwner` 仍持有唯一 parent source 与两个 local owner；SoS 复用原 `BootResidentGatewayAdapter`、control page 和 runtime mutation gate。没有新增 runtime registry、proxy Process 或 gateway 服务。

本片只提供受保护的实例观察。Wired payload queue、export/import permit、remote caller admission、receiver-local Invocation/Handle mint、实际 Buffer copy、两侧独立预算/Audit、terminal/cancel/ack、peer death 撤销和真实两 kernel RPC仍归原3.1开放。B3/B4、完整9/4 producer、资源freeze及guest不勾选。

## 原 owner 接线

- `BootPrivateHandoffFunction::LocalWorkspaceChannelBinding = 3`：原 `SBH1` private extension，六个参数零，`c4-memory-import` 下解析，其他opcode/脏参数拒绝。页为 `SOSLWB01`/version1、exact4096B；request、unavailable、paired 三种形状严格核reserved及完整request回显，见[协议§6](../../../../docs/interfaces/kernel-abi/local-workspace-channel-v1.0.md#6-受保护的实例查询-v1)。
- 原 `parts_mut` 从实际 stopped execution 的 workspace/root/hart 认证sender；两侧只取原 Published owner。`channel_member` 核原 Bound/Frozen session、Entered kernel及原backing；Frozen额外核platform frozen receipt与runtime mapping。peer尚未Bound返回unavailable，失败/隔离/未发布peer不产生paired。
- 同parent的attempt、physical slot generation、source epoch、source digest必须全等，两VM kind相反、logical workspace不同、machine epoch相同。logic generation取原machine root profile留存的memory admission；kernel generation取原InventoryBound BootGenerationId；revision取原bootstrap header已进入kernel receipt hash的exact digest。它们不借用HS物理slot generation或source epoch。
- `channel_generation = max(两个原非零、不同的control reservation epochs)`只标识该parent原reservation authority的固定mailbox pair。它不证明独立payload queue incarnation/重建或peer death处理。完整业务request tuple仍须由后续原admission核验。
- NORMAL initial handle准备早于自身Frozen，故查询消费Bound或Frozen，避免导入与自身Frozen循环前置。source关闭后只用原session、receipt与retained profile，不重读parent bytes或申请已closed source presentation。
- 原SoS `exchange_control_page` 完整页写入→fence/ecall/fence→读到私有work_page→解析；boot InventoryBound初始化后和interrupt-disabled resumable idle gate实际调用新query。unavailable/失败清观察；原unresolved resident `PendingUncertain`阻塞，完成的`AuthenticatedRejected`缓存允许查询且原缓存保留。查询不推进resident sequence，不修改原MM journal、promise或退款。

## 实际验证

| 最终控制 | 命令 / 结果 |
|---|---|
| shared enabled | `cargo test -p shared --features machine-generation,c4-memory-import --lib --message-format=json`：339 passed / 0 failed / 0 ignored |
| shared disabled private opcode | `cargo test -p shared --features boot-handoff --lib --message-format=json`：312 / 0 / 0 |
| SoS M1 | `cargo test -p sos-kernel --features formal-m1 --lib --message-format=json`：1203 / 0 / 4 ignored |
| SoS default | `cargo test -p sos-kernel --lib --message-format=json`：1080 / 0 / 4 ignored |
| HiveBase数据harness | pinned `rustc --test --edition=2021 --cfg feature="c4-memory-import"`；七项逐一数据规则和原receipt控制，7 / 0 / 0；独立复验22个原item完整字节，没有native owner/backing/VM执行 |
| 实际JSON RV64两库 | `cargo build -p sos-kernel -p hivebase --features sos-kernel/formal-m1,hivebase/formal-boot,hivebase/c4-memory-import --release --lib --target targets/scriptos-rv64.json -Zjson-target-spec -Zbuild-std=core,compiler_builtins -Zbuild-std-features=compiler-builtins-mem --message-format=json`：RC0，两个library artifact `fresh=false` |
| 规格/格式 | `openspec validate c5-normal-workspace-runtime --strict`、最终 `git diff --check`：RC0 |

新增18项机制控制：shared7（canonical/zero/完整correlation/kind/status/截断/所有reserved/None smuggling及encoder失败不写）、HS4（对称parent projection、两logical generations、完整parent drift/role/identity/epoch拒绝与原receipt/profile选择）、SoS7（两向pair/unavailable、malformed/uncertain/fatal清观察、pending与cached rejection、非M1/相关漂移、original request projection、原MM穿插恢复）。host fixture不是机器权威或双VM通路。

原MM联合控制沿真正`MemoryControlAuthority::transact_anonymous`：unknown Prepare→同一adapter实例查询→认证Conflict→再次查询→exact Prepared恢复；原anonymous_operations/import、VM capacity和原placement逐项不变。Query transport与MM transport分开选function，共用页；MM每次从原journal重编码自身request。`AuthenticatedRejected`控制也调用原resident classifier，当前preflight仍按原路径返回缓存status并映射Fatal；本片未改这条既有分类。

review agent按NoCargo约束独立执行24项exact控制，每项实际RC0、1 passed、0 ignored；18项新机制+6项原owner/receipt门。Root实现侧重新读24个实际stdout/stderr、52个引用文件hash、每项binary前后hash及667个reviewer保全v5 source的实际bytes，均与owner保全相等。v1报告的HS source-only历史范围保留，v2补充独立HS7执行；不合称HS trap/VM验收。

## 构建输入与边界

原toolchain为`nightly-2026-07-20`，rustc1.99.0-nightly(9f36de775)、Cargo1.99.0-nightly(3efb1f477)。独立target、incremental=0、jobs=2、offline；native flags为`-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no`。v4保全667份声明输入、所有原Cargo JSON/stdout/stderr/argv、实际二进制及91份raw dep-info；声明input map不冒称含全部工具链/registry字节。

v5与v4只有两项差别：HS `cfg(test)` fixture改为真实`MemoryPageLimits`字段literal，以及协议§6。全部当前owned Rust匹配v5；SoS生产/测试和HS生产Rust与v4完全相同，native `.d`不读该HS test file。HS数据harness从v5提取22个原定义/impl/fixture函数，原pair tests直接引用v5 path；compile argv、原item SHA、实际binary及run receipt保全。compile receipt在实际RC0后组装，不声称compiler时另有before/after capture；Root和reviewer在运行前后独立核源。

开发失败保留：v1 shared338/1为另一旧opcode3 invalid期望未同步；v2 SoS fixture私有MAX_BOOT_ROOTS import编译101；v3 SoS1202/1/4为新MM fixture错用boot generation3对原journal7，原StalePermit门不改；macOS HiveBase整crate host编译101为sbi-rt43个RISC-V寄存器错误、无test artifact/执行；数据harness首编译因fixture不存在`MemoryPageLimits::new`失败后改正确literal。任务EOF空行亦修复后复查。上述为开发/平台失败，不称已确认产品漏洞因果red。scratch证据拼接脚本在compiler前的错误只留工具转录，不补造成功receipt。

实际native局部stack记录：HS `dispatch_exchange`54,272B；SoS query432B、runtime refresh176B、boot wrapper16B、resumable idle1328B。原BSP boot stack128KiB、secondary16KiB未改；局部帧不能代替完整ELF调用链、sret悬挂前缀、indirect/recursive与Wired闭包证明。本片没有linked boot/kernel ELF、完整`verify-formal-hs-stack.py`验收或QEMU运行。

## 保全与磁盘

[复验工件](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b3-protected-instance-binding.tar.xz)：43,705,636B，SHA-256 `fff3e34f5f7eade4b4524179c9064463f685eb779235006d6ded118bd0dda9c4`。内含3613个payload成员，2732个指向已核内容的内部hardlink；实际逐个member bytes/hash/mode复验。manifest SHA-256 `e77d55107161261df44d2fafa7ed2cb7941bf8e2a50723fc764fed684b02a84e`。

保全目录 `/tmp/scriptos-b3-binding-evidence-20261007`。archive验证后删除本片 `/tmp/scriptos-b3-binding-target-20261007` 的1045个文件、902,119,479B（约860.3MiB）编译产物；与保全inode无交叉，清理后所有payload bytes/hash仍相同。实际cleanup receipt `/tmp/scriptos-b3-binding-cleanup-20261007.json`；本次清理时剩余磁盘约41.4GiB。原review目录、foreign WIP及先前保全不动。

主要保全binary SHA：M1 kernel `6da1bd8999927276c92f4696d59829e4f65e559ce0ff743b88fb24145bc19621`；HS数据 `d565d6a55fe75f993aa794e59dc61a673868e1a354131b62d6ef226fcb830fa3`；native HiveBase rlib `fe1b3c8222e984d72ac5e4ab478b72844c8ff237ea142a532e3cd40acf4d0542`；native SoS rlib `34830a2c45537835ac86665143c71fb354e4de915092dfd32af2991fa47e1316`。所有bytes/更多SHA及原argv见工件中的实际receipts。
