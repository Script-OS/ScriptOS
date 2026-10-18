# 普通 PM 回收原事实读取 Core

`ORDINARY-PM-RECLAIM-OBSERVATION-CORE-01`，基底
`bf5c5f4621680879f7926412d43018176a76f626`。健康 PM 后续主动推进需要从原 Kernel
事实读取阶段和真实 ExitOperationId；现有 Coord grant 只标识 generational Process，
不能从 PID、LifecycleEpoch 或零值推导退出操作。本片只补这个有限只读前置。

## 原事实与权限

修改仅 `lifecycle.rs` 的一个 re-export、原 `lifecycle_ordinary_reclaim.rs` 与原 System
World 测试文件。新增一个短借用 enum，投影 Prepared、Live、StartFailed、ExitPending、
Reclaiming、Completed；getter 只读原字段，Term/Completion 返回原真实 exit。没有复制
完整 CompletionRecord，没有新增持久 owner、phase、cursor 或容量。既有 wire observation
编码为 1280B，这不是 Rust struct 大小测量。

入口从 caller 原表精确 resolve Process raw/local generation，要求 canonical、nonborrow
CoordinateReclaim facet；随后按 exact Process object generation 读取原 slot/tombstone。
仅允许完整同 workspace 的普通 System，核 context.process 与 System package instance；
User/显式 BootRoot context 拒绝。没有 ACK、Close、阶段或 capacity 副作用。真实 Root
membership 双向、Active/current/sealed PM 五元组以及阶段 MC/AS physical epoch 联合留给
Runtime；此 Core API 自身不是运行或回收 permit。

先查 exact old generation 的单 completion tombstone，再看当前 slot。ACK 允许复用槽，
不会抹去原历史 completion；新 Prepared/Live occupant、最大 generation 的 Retired 都
可保留旧完成观察，直到下一份 completion 覆盖。新旧 generation 不能互认。

从原 Discover 校验提取共享 `bound_completion`，完整保留未 ACK 的 Vacant next-generation/
max Retired 条件和原 Term/Finalized/HandleTableClosure/AS closure/可选 IPC、Device 的
交叉字段检查；ACK 历史沿既有 `process_slot_is_after_generation` 检查。原 Discover 仍只
取未 ACK completion，语义不扩大。Prepared/Live/StartFailed 核原 slot 与可交叉字段，
不宣称已独立校验 AS arena、MC lease 或检测单字段自洽变造。共享函数已实际发射，故
不能把整个改动称为未发射或零成本。

## 七项新增对抗执行

原 System World 的 14 个旧测试 attributes/cfg/signature/body 保持，新增七项：

- 原 Acquire-before-Start → Prepared → Start/Live → D90 → Reclaiming → D130/finalizer
  → Completion，逐阶段借用原事实；Live/Completion 用 ptr::eq 核原引用，Term 核原
  exit/epoch 并沿原借用，PendingAck 与表不变。
- 原 abort 的 StartFailed 没有 Term，不伪造 exit；不声称覆盖失败启动的完整物理尾。
- exact canonical grant、满表只读、wrong raw generation、typed Close/stale raw 与槽复用；
  canonical Coord 的 Borrow 在原 transfer gate 被拒绝，不冒称隔离测到 reader 的 borrowed 分支。
- BootRoot/User/workspace generation/context/process/package/Term operation 漂移拒绝且零效果；
  人工 Kernel 发帽仅用于入口负控，不作为真实 PM current gate。
- 原 completion ACK 后同槽新 Prepared/Live 仍读旧 generation，下一份 completion 覆盖后旧 raw stale。
- 原真实 completion 的 exit/closure/epoch/count/context 交叉字段破坏均拒绝，不改变 PendingAck。
- 唯一 seed 是 max-generation 分配边界，随后真实 Start/D90/D130/finalizer/ACK，Retired 保历史。

这些是 Host 内原 Lifecycle/Fault/Resident 执行链；World 仍用 NoopPublication，coordinator
是原 MM/BootRoot owner，resident scrub 使用原 Host receipt seam，IPC 为空且无 Device。
不能代签 Native PM trap-return、实际 current PM、生产 HS backing release、VM/scheduler
或健康代主动 progress。原 SourceCaller 已有真实 Runtime/PM-current 路径作为回归门，
不将它与 World 新 reader 测试拼接成尚未实现的 Runtime reader caller。

## 完整 Host 与当前 producer

三份均完整 `--lib`，无 filter、两 test threads、RUST_MIN_STACK=33554432、jobs=2、
CARGO_INCREMENTAL=0、test debug=0，stable/offline/locked。default 1190PASS/4原ignored，
formal 1571PASS/5原ignored；对照 Wire 原完整名单，均只加同七项 OK，原结果、多重度、
ignored 完整 reason 与三个 should-panic 名字保持。未缩 roster 或把 filtered 诊断充验收。

完整 SourceCaller 实际 1587PASS/5原ignored/0failed/0filtered，elapsed 506.979s。
实际保存 Host executable 是 Mach-O arm64，71298208B/`329f8e72133ce8fb9bbda4af9437a98f02fcb21df6987a0b915847c7aab4b157`、fresh=false，
不是 RV64 ELF。原 Wire 全部 1585 个结果事件保持，仅增加七项；完整旧 ignored reason/
should-panic/multiplicity 保持。当前 713 source、producer711、22份公开新产物输入前后
稳定；opaque assembled Source 只核 stat metadata，payload 仅由原 compiled Rust parser
消费，agent 没有读/hash Source/raw/private key/handoff。

全新原 machine producer v1 独立 238.301s、20calls 与完整 13 Native stack/SP 全通过。
输出 `m1-native22-pm-reclaim-observation-core-bf5c5f46-20261018-v1`；当前实际 SYSTEM
Kernel3190120B/`ebffb02b9f2b0f4f3ee4a2ae0b4d7e17ce5c17d7e6f6581414a15dc06d04f8ce`，
NORMAL3174552B/`a1f3335c565f2d7898d9c4e8e7dfe33b0338ff2b759f17dbdbf8d79bbffb2d08`，
Boot991248B/`0fd9048335d77313d4aeba37bbd083c8820dec3d0cfe282642504d9f890245a3`。
这是当前源码新编译与新 SourceCaller，不复用旧 ELF 充当前执行。旧 Cargo 路径已清，
Wire v13 的公开保存 Boot/Kernel 与 receipt/dep-info 副本仍可直接比较。

## 实际链接成本与完整 55 门

两侧新 ELF 在当前原完整 checker Kernel block 执行，全部 55 门与原 fixtures 通过；
逐 name/value/multiplicity 保持上一片 55 项：capability98240B、薄 Discover dispatcher
完整 closure19552B、runtime max248400B、bootstrap65456/65296B、restore0，BSS 各30904320B。
原 53runtime roots、5boundary、递归、missing-size/UNKNOWN 失败门和 507904B runtime/
16384B retained prefix 预算均未改。actual dispatcher prefix frame1008B，完整 Discover
20560B；相同 prefix 结构/frame 与当前全汇编门通过，不声称 normalized bytes 全同：
部分 jalr relocation immediate 改变，uaccess-resume 保持。

共享 `bound_completion` 实际 FUNC448B/local frame0，Runtime Discover 可达函数81→82；
实际 Runtime `discover_formal_ordinary_pm_reclaim_target` local frame1584B，薄 dispatcher
112B，完整 closure 仍19552B。两 Kernel 文件比 Wire 增296/304B，.text各净-504B、
.rodata各+8B；FUNC/SIZE/CALL 图并非逐字相同，不能从 depth 不变推无代码改变。
Boot .text511840→511888B（+48），.rodata 尺寸77532B同但 hash 变，.data27616B逐字同、
.bss2996016B同；两份 Boot 文件总 size 同不代表 text/指令相同。

完整 Kernel FUNC/SIZE 与两 PM symbol/stack inventory 未见新 reader/enum 名称，只能
说明这些已保存 inventory 中没有其发射符号/生产 caller；reader 的未来生产成本未测。
Native13 的39份 depth/stack/symbol 输出与原投影保持，PM 两侧仍64896B/8880a05a…，
depth11728B≤65264B。上述均是静态 linked-image 成本，不是 Rust struct/cache 布局、
runtime peak、Guest 或 M1 验收。

## 冻结收据与后继

本地证据目录 `target/evidence/m1-20261018/ordinary-pm-reclaim-observation-core-v1/`：

| 收据 | bytes | SHA256 |
| --- | ---: | --- |
| before-extended-v2.json | 121089 | 742d18f96dfe5cc35da30fce0b099b67d93deebf1683db6ff6ee53664e3ecdfd |
| source-candidate-v2.json | 118226 | 4b42216707e7669e86a75472057856834ca8a5278790d7f4fe92a0314a7f1265 |
| source-candidate-v2.patch | 32874 | d4dafc0161e85f876fdb8b01abdc0211a134ff5953a8d531a9e504d4b33805be |
| kernel-default-v2/receipt.json | 1085 | c54266dd7b241d22587be0a3fa13c3bb5b1b18c386d2d75156435f9b62b72f90 |
| kernel-formal-v2/receipt.json | 1082 | c59aac04fd306bd2809d793e21d682e0c882f277f24f171a7459a14dde57195c |
| source-caller-full-lib-v2/receipt.json | 1222 | 6af8d2b5f5205ad985f4b851ca627151b2daa6b410f62fb18f85094da2fcc041 |
| resources-v2/receipt.json | 8871 | ea33718480dba1b096c98bce9ad85511118af7837a62cf702405a97ecae94119 |
| core-host-rosters-v2-luna.json | 20341 | 5aca74271950e422d026d728657d0ae89d995e43dc8b29208d685df54b773bb5 |
| core-source-caller-roster-v2-luna.json | 22884 | e068f7d270e9c3028e922b58e75987bd6047bcef3adc7d61ed4501361a8e1f48 |
| core-linked-cost-v2-luna.json | 38505 | c1e64ef5a506d91e0097585295095d829db9da8bbfe4684668796a28b54c8817 |
| boot-sections-root-reviewed-v1.json | 1590 | b5771937d29bd2377149b19678e341e80a6df8306c58388be6706187dce3354b |
| format-wrapper-failures-v1.json | 587 | c09ef03580b8e20a55cc33b64a40ee689e9f73409c475450e41b0c05564ae33b |

candidate-v1 仅格式化前快照，未编译；前两次 formatter wrapper 分别因 pinned nightly
组件缺失、stable stdout filename header guard 在写产品前停止，原失败保留。最终仅格式化
新增范围，旧范围不重排。v2 是全部实际 Host/producer/静态门和最终 patch 的同一冻结源。

Root 冻结三份 Rust 完整 patch、新证据与 handoff，review owner 仅将本 Core checkbox
置完成并追加三份审查账本；复核本地链接、两个 OpenSpec strict 与 diff 后单独 commit/
正常 push。结束的自有 Cargo cache 后续精确清理，保所有公开工件、dep-info/build metadata、
收据与 opaque 原输入；不归因其他项目磁盘变化。

后继先补同一 Runtime gate 的 actual Active/current/sealed PM、Root membership 双向和
阶段 physical owner 联合：Live/Term 复用各自原 preflight；Prepared/StartFailed 沿原
permit/lease/seal 定义完整 MC join；ACK completion 用原 closure，不重建已退休资源。
Core borrow 只在同 gate 短投影。之后仍需 active bulk current-peer/frozen-target 合同、
survivor wakes、单目标 bounded step/原 lease Unknown 重试与实际 progress sequence；
完整 DeathJournal先收→exact ACK、Assembler 持久 consume/typed target Close、原
Unhealthy+ordinary Pending 整代尾、生产 transport/Device、第7/8/Guest/F1/F2/M1保持开放。
见[handoff](../handoff-20261017.md)与[静态根覆盖](20261018-m1-pm-static-root-coverage.md)。
