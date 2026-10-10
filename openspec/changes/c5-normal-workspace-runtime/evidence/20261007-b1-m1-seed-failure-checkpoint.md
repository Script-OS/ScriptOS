# B1 2.5 seed failure：实现 checkpoint

父提交：`9911404752da6e20e4812da1e52ecdd15314506c`。本片沿原 B1 2.5 实现，保全当前产品修改和可重放控制；**2.5、2.5.3、2.5.4、2.5.5 与 device-retry 均保持开放**。此前 2.5.1 分类前置与 2.5.2 exact completed-root 消费的验收范围不变。

## 原 owner 内的修改

ledger 从 exact root TerminationFact、machine-approved Foundation mask 与依赖图推导不可用根，不增加持久 unavailable mask；Started/Ready 保留诊断。seed loss 保持 Active，Foundation loss 保留首个全代失败。Start、Ready、当前与 prospective scheduler admission 共用批准事实；扫描跳过 blocked 候选，继续检查独立候选。Wait/IRQ/terminal successor 的 future wake 在原首次 effect 前预检，未知或 stale 错误仍拒绝。

Native ABI 13 的 StartCommit success payload 为 `[Started, epoch, sequence]` 或 `[TargetFailed, epoch, canonical non-success status]`。后者要求原 post-MM 未启动目标的 Life StartFailed、ledger Term、fault rollback 与 unpublished detach 精确一致。PM 仅对已认证 roster 的 WorkspaceSeed TargetFailed 继续；Foundation、错误 grant、非 canonical 或未知回复仍失败。Consumed retry 返回原 StartFact，Aborted retry 不重开事务；终态 Close 沿原观察所有权和 typed abandonment，不用 status 代签回收。wire 细节见 [Native ABI 13](../../../../docs/interfaces/kernel-abi/native-abi-v13.0.md)。旧 ABI 12 实际九根工件仍是历史证据，最终 producer 必须重建。

Ready MM 的 FaultTerminal 回复尾部使用原完整 current/StartFact、Ready、Committed handoff、Active control 与 PM admission barrier。早期 PM/MM 两根的 Armed/Prepared validator 保持原窄形状。Active seed 回收在原 IPC、Device、anonymous、layout/address-space 与 final release owner 中选择 exact Term/D90；独立 Wait 与 MM control 保留，completed-root 仍先核 closure/completion/双 ACK 再跳过。Unhealthy 保留全代 Wait 0、PM barrier 与 MM retirement 条件。

Device Stop 的 unknown status 或 malformed success 只在已准入 transport、exact original Stop request/stage 内返回 WouldBlock，保留 Revoking journal。HS backend 将已 begun Quiesce/Release 的 reset timeout、queue-ready stuck 或残留 interrupt 返回私有 `ResetPending=7`，同参数可重试。wrong hart/SIE/tuple/state、foreign journal、quarantine 和其他 known rejection 保留原拒绝；Begin 不能消费 ResetPending。这没有新建资源或清理 owner。

## 实际控制与边界

| 冻结 label | 实际结果 | 验收范围 |
| --- | --- | --- |
| `three-owner-scheduler-scan-counterfactual-red-v1` → `kernel-joint-full-v1` 的同名 exact test | 101 → 0 | 只替换原 `preflight_formal_next_ready_target` 的 admit 判断；blocked slot3 → 独立 slot4。不是早期夹具失败的重命名。 |
| `kernel-joint-full-v1` → `kernel-joint-full-v2` | 1190 pass/2 fail → 1192 pass/0 fail，均 4 ignored | 两个旧 cfg(test) PM fixture 的 table snapshot 移到 staging commit 后；原生产 from-ledger 门保持。 |
| `kernel-fault-joint-full-v1` | 1192 pass/0 fail/4 ignored | 最终完整 M1 host suite，含下面的 Fault/PM barrier owner 联合控制。 |
| `kernel-joint-default-v1` | 1076 pass/0 fail/4 ignored | Fault 联合扩展前的完整默认 suite。 |
| `kernel-fault-joint-default-v1` | 1 pass | 最终默认配置同名 MM/PM barrier 控制；不冒称再次执行完整 suite。 |
| `pm-joint-consumer-v1` / `pm-joint-single-v1` | 9 / 7 pass | PM 的 M1 / C4 普通配置消费控制。 |
| `runtime-typed-abi-v1` | 1 pass | Started/TargetFailed canonical decoder；未知 tag/status、零值与旧布局拒绝。 |
| `device-stop-pending-red-v2` → `device-stop-pending-green-v2` | 6 个 unknown/malformed cases 失败 → Device 33 pass | 原 kernel gateway Stop 请求及 same-op journal 的因果对照。 |
| `hs-stop-fixed-red-v1` → `hs-stop-fixed-green-v1` | 6 个 backend cases 失败 → 49 pass | 原 HS stop authority/backend；119 个冻结本地 compiler inputs。host scaffold 有原已记录的编译桥接，两个不适用 host 的原集成 fixture 排除，不能称完整 HS suite。 |
| `kernel-device-reset-pending-v1` | Device 33 pass | HS ResetPending 的 exact stage/payload/operation 消费与 known rejection 对照。 |
| `native-checkpoint-sos-v1` | RC0，fresh=false | 原 `targets/scriptos-rv64.json`、formal-m1、build-std recipe 的 unique library artifact。 |
| `native-checkpoint-hs-v1` | RC0，fresh=false | 原 RV64 HS formal-boot/c4-memory-import library artifact。 |

最终两个 host joint fixtures 使用实际 Life、FormalPublication 与 ledger owners。六根有限 scheduler fixture 覆盖 prospective loss、blocked 扫描、真实 common Wait terminal wake、原 D90、stale 预检和 VM/publication Running 切换；VM callback 是 host 控制，未执行 supervisor trap。

三根 Ready-MM fixture 经过原 production Start、MM Ready、handoff 和 control commit。最终 c4 控制使用原 FaultDispatch 的 capture、delivery、MAC/epoch 身份核对、wire envelope/reply codec、ordinary D90/freeze、after-freeze terminal 与 duplicate AlreadyCompleted。future commit 后再重核 MM current 五元组和 terminal source，原 continuation 仅改变 a0..a3 与 sepc。Active 分支继续覆盖 selected IPC closure 保留独立 MM registration/control，再由原 canonical idle scan 恢复 PM；Foundation 分支提交原 PM D90，精确得到 ProcessExiting barrier 后切 VM idle、清 pager current，control 留待原 MM 退役。

该 fixture 的匿名 layout HS-Committed 边界是原匿名 fault 测试的有限输入，resident gateway/source policy 同样是 finite fixture。没有执行 RV64 CapInvoke、真实 descriptor/uaccess、硬件 trap-return、真实 Device pending → 完整 idle 循环 → survivor Running、完整 anonymous/AS/final selected 回收和双 ACK，或 Unhealthy 全代 MM retirement。实际 SYSTEM9/NORMAL4 producer、完整 native ELF/call-stack 与两侧 guest 均未由本片交付。开发中的 import、Wait sequence、旧 PM snapshot、stale plan 与未 adopted hart 失败保留为诊断，不作为新的产品因果反例。

## 固定输入与重放

最终 Rust 修改共 18 个文件，逐字节等于最后 M1 full suite 与两次 fresh=false native 构建的源。`checkpoint-owner-inputs.json` 保存路径、完整 SHA 与父提交。最终 22-primary manifest SHA：`a35da80aba15453f65b6fd3fa301e55769fb4e807afb22f81b28faf030c6eb90`；665-local compiler manifest SHA：`a023a9226ed517014a2a385c1c351b5aa562321f0e6a2f02be13c43f925e04fe`。22 条中另四条为任务/合同文档；本证据及任务说明在构建后保存，不混称 compiler 读取。

最终 M1 host artifact：54,098,056 B，SHA `74284e2d5962fb772654a57adea224ce6ce1d6cf1863e6d4eb64878880c879e8`；SoS rlib：23,175,120 B，SHA `131be2319ea6e1ff475ff643f33fac080de6b3c0559d27e70cce74e5677d71ab`；HS rlib：4,377,854 B，SHA `d62f7b24b0510668896bb1a74c2937664ec8fa958b48ae0bbf3074cfc5c1956a`。每个所选 artifact 的 binding 保存实际 Running/compiler-artifact、source manifest、receipt 与字节 SHA。更早 `native-joint-hs-v1` 是明确的 fresh=true 缓存观察，保留其 fresh=false origin 链，不与最终重新编译混用。

`cargo-final-metadata-v1` 保全 652 份 raw depfile/fingerprint、1252 份引用内容；v2 保全最终 519/1102 份及 toolchain 身份。两轮都是当时 owned target 的 union，不是单 rustc process 的完整读取 trace。最终 SoS/HS stack-sizes 有 18/16 sections，仅是 per-function compiler 数据，不能相加成未经验证的全调用链栈预算。

归档保存所选可重放实际 artifact、所有开发 logs/source snapshots、两个 metadata union、runner/binder 与 manifest；相同字节采用标准 tar hardlink，逐 member 回读核 hash。其他开发 log 不承诺其中引用的 mutable target executable 仍存在。解包到新的临时目录后，可按 `binaries/{label}.json` 对照其相对路径和 SHA 执行 host exact test；重建配方是 `logs/{label}.json` 的 argv/controlled_env，依赖 recipe 的原绝对 source 路径需要对应 workspace。archive manifest 是归档内容的完整清单。

[冻结归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-seed-failure-checkpoint.tar.xz)：85,703,408 B，SHA `f6483231a620ba0310cbfe5545dfd519e4f3b2bcdc3780e7264a8b419e519b34`。manifest SHA `51082ae8455924360e0190055921fb59594fa5d2f2d3d1ee881934c82986ff18`，16,639 payload files、14,095 content hardlinks。最终核验顺序读取每个 regular member，再按已核对的 bytes/SHA/mode 验所有向前已存在的 hardlink 目标；没有未验证目标或环。初版随机 seek 验证反复解压同一 xz，已在写入完成后停止该验证，改用等价的顺序核验；归档字节保持原样。

## 协调与磁盘

独立 review chat 保持 NoCargo/read-only，已复验 scheduler single-production-gate 反例、旧 PM fixture 对照、Ready-MM/IPC 有限前缀、PM 9/7 与 native/cache 输入链；Fault/PM barrier 扩展继续交其独立核验。review 没有代签开放的完整 runtime/guest 验收。

本轮只清理自己拥有的 `/tmp/scriptos-b1-m1-seed-failure-joint-target-20261007`：两次分别 993,928,473 与 848,447,543 logical bytes；清理前保全 artifact、raw metadata 与引用源。冻结产物的 exact-byte hardlink 去重另见 retained receipts。其他 agent 的 Cargo target 和未提交文档没有清理或提交。
