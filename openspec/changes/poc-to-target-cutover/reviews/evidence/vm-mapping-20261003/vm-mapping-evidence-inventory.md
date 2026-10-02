# VmCore mapping / unmapping / protect / root / ASID 只读证据索引

固定检查 HEAD `631abfab4344ef54d3019cc9dc5b0442de788bf5`。本文仅映射规范任务、VmCore 声明、选定 production 接入点与已声明测试。函数和测试声明行号用于定位源码，不证明代码执行或系统行为。Host VM tests 是 Rust 内存模型下的 host fixture；源码字符串检查单列；硬件 RFENCE / `sfence.vma` / `fence.i` 只有 target-specific 实现，未在此处执行。没有使用空 callers 或局部 Atlas 缺项推断全仓不存在调用。架构文档提供规范依据；实现源码不反向成为 authority。本文不作架构决策或缺陷判断。

## HEAD 与读取文件 SHA-256

| 文件 | SHA-256 |
|---|---|
| HEAD commit | `631abfab4344ef54d3019cc9dc5b0442de788bf5` |
| `crates/sos-kernel/src/vm.rs` | `0ad6b8260b34819448ef2a3dd7be2d2b053bf001d86c37b1255f425b43a231f0` |
| `crates/sos-kernel/src/lifecycle.rs`（production 接线与 host fixture 声明） | `6ed0760758eb861d07e60d391e2477b568b91b7ed231aaf893a330d82aacdc92` |
| `crates/sos-kernel/src/lifecycle_anonymous.rs`（anonymous install/terminal 调用点） | `e58be5d8174dd45ff7a163240795e169790b0e167fcbd7859893da39a9a9eb32` |
| `docs/architecture/kernel/address-space-and-memory.md` | `2530b010fb942ca9be47ae93de5c6b8c7cec99ee5b048fe2633560cfac8f7acb` |
| `docs/roadmap/milestones/m1.md` | `92f37d32bc9610c63a5c5eb4e49ff1ee141f0ebc6602e1266f7d12b2789ee5f3` |

## Authority / task 对应

| 权威条款或 roadmap task | 可复核要求 / 对应机制 | 实现与测试索引 |
|---|---|---|
| Address-space-and-memory §2.10.1（页表页、leaf attachment、ASID） | 三类容量分开计量；`LeafAttachment` 是 ResidentPage 派生执行索引；先 attachment、后 PTE V 发布；prepared map 必须 commit/abort；exact generation 防 stale reuse。 | `vm.rs:212-227` `TableRef` 含 slot+generation；`:249-250` prepared leaf reservation；`:495-569` Resident/Device owner 与 reserved/publish state；`:2418-2430` `page_index` 校验 generation。VM test refs：`:3963` prepared map publish；`:3709` stale table handle。 |
| Address-space-and-memory §2.10.1（unmap / protect） | unmap 以 exact root/VA/PTE/ResidentPageId/slot 准备 Retiring，PTE 仍 live；abort 恢复；commit 清 PTE/parent、shootdown 后才释放 leaf/table。protect 同样先 Retiring，新增 X 后加 I-cache closure。 | `vm.rs:1801-1822` prepare unmap；`:1856-1935` abort/commit unmap；`:1996-2087` protect prepare/abort/commit。Tests：`:3983` unmap abort；`:4012` protect identity/linear；`:4052` exact-generation unmap。 |
| Address-space-and-memory §2.10.2（Resident vs Device） | owner 使用 tagged `Resident(ResidentPageId)` / `Device(DevicePteOwner)`；Device 不是 resident RAM，普通 resident protect/unmap 不代替 device owner teardown。 | `vm.rs:495-509` owner enum；`:1582-1595` Device prepare；`:1745-1784` device commit/abort；`:1940-1947` exact-owner device unmap；`:2025-2029` protect 拒绝 Device。Tests：`:4400` device NX/owner/revoke；`:4742` root detach 对 device leaf fail closed。 |
| Address-space-and-memory §2.10.3（exact-hart closure / ASID switch） | active 与 resident hart sets 分离；switch 前预检 exact old/target，目标先 translation + I-cache closure，hardware switch 后只写固定 ledger；mutation 对 resident set RFENCE，ACK 后才回收；ASID 仅在 root 已 free 且 active/resident 清零后复用。 | `vm.rs:229-238` binding；`:947-1053` switch preflight/commit；`:1092-1118` shootdown/I-cache；`:2301-2357` ASID allocate/release。Tests：`:4791` residency after switch-out；`:4885` prepared switch；`:3870` mutations shootdown/I-cache；`:3829` ASID wrap。 |
| Address-space-and-memory §2.10.1、§2.10.3（root free） | `free_root` 核对 exact TableRef 和 ASID root 绑定、拒绝 active、预检树中无 leaf/alias/cycle，清本地 PTE 后全量 resident-hart shootdown，ACK 后释放本地表页；ASID binding 由 owner 后续释放。 | `vm.rs:1175-1200` `free_root`；`:2341-2356` `release_asid`。Tests：`:3727` full tree/shootdown；`:3753` deep chain；`:3709` stale generation；`:4601` resident attachment gate。 |
| Roadmap M1 必需全量：MM-1 / PAGER-1；M1 最小切片：MM-2 / PAGER-2 | `m1.md:111-113` 将 VM/address-space 与 pager task 列入 milestone；MM-2/PAGER-2 的 CoW、通用 file-backed/shared writable 属于 M1 外，PAGER-2 的 anonymous-zero、sealed image、stack guard/growth 属最小切片。该 task 表是范围归属，不给 VmCore 单独定义新增接口。 | `lifecycle.rs:5061-5109` AddressSpace begin 分配 root/ASID；`:7544-7643` 的 immediate mapping helper 明确 `cfg(test)`；生产 initial mapping 通过 `:6405-6537` reserved slot/leaf + bind/commit 接口；anonymous transaction 调用点在 `lifecycle_anonymous.rs:56,120`。 |

## 事务与 production 调用点

| 操作 | VmCore 物理声明 | 外层实际接入点 | 既有测试声明（层级） |
|---|---|---|---|
| Root / ASID 初始化与 exact handle generation | `vm.rs:1161` `alloc_root`、`:1175` `free_root`、`:2301` `alloc_asid`、`:2343` `release_asid`、`:2419` `page_index` | `lifecycle.rs:5061-5109` `address_space_begin` 创建 root/ASID 与 AddressSpace generation；D90 teardown `:21193-21198` 按 root-free 后 ASID-release 顺序 | `vm.rs:3709` stale TableRef；`:3858` root alignment/generation；`:3727` root release。均为 host VM fixture。 |
| Resident 4 KiB map：prepare / bind / abort / commit | `vm.rs:1310-1319` convenience map；`:1327-1345` map prepare；`:1698-1743` commit/abort；`:1350-1393` backing-independent reservation 与 state | Production initial mapping wrapper `lifecycle.rs:6482-6537` reserve/bind/abort/commit；bulk publication `:11282-11677`；anonymous install `lifecycle_anonymous.rs:56-124` | `vm.rs:3963` prepare 不发布、commit 发布；`:4515` abort 归还 reservation；`lifecycle.rs:35573` mapping 记录待全部页 commit 才生效。host fixtures。 |
| Resident unmap：exact ResidentPageId、abort、commit | `vm.rs:1795-1799` ordinary single-page path；`:1805-1823` prepare；`:1856-1935` abort/commit，回收受 shootdown 顺序约束 | Live/initial mapping path `lifecycle.rs:6671-6756,7258-7421`；anonymous terminal paths `lifecycle_anonymous.rs:517-519,801-803`；D90 owner teardown `lifecycle.rs:21183-21198` | `vm.rs:3983,4052` abort 与 generation exact commit；`lifecycle.rs:35619` live mapping removal abortable；`:35735` Building unmap/protect/remap。host fixtures。 |
| Protect：保留帧身份、精确 generation / permissions | `vm.rs:1998-2002` ordinary wrapper；`:2007-2047` prepare；`:2050-2087` abort/commit，新增 X 走 I-cache sync | `lifecycle.rs:7709` `address_space_protect`；跨 AddressSpace bulk prepare/terminal 使用 `:11425-11641` 与 `:11989-12390` 的 prepared owner plans | `vm.rs:4012` identity/exact/effect-free/linear；`:3554` map/query/unmap/protect roundtrip；`:3643` W+X 拒绝。host fixtures。 |
| Resident 与 Device leaf 生命周期 | `vm.rs:1582-1605` Device prepare（owner token、无 GPA/PTE 发布）；`:1745-1784` Device map commit/abort；`:1940-1993` owner-checked unmap；`:2025-2029` Resident-only protect | `lifecycle.rs:13033,13178` prepared device mapping lifecycle APIs；`device_gateway.rs:3912` 的注释定位 revoke 逆序 composite（不把该注释当执行证据） | `vm.rs:4400` device NX/exact revoke；`:4439` device prepare abort/page-pool alias；`:4742` whole-root detach 拒绝 Device。host fixtures。 |
| Whole-root resident detach / free-root gate | `vm.rs:1207-1234` read-only detach prepare；`:1240-1305` commit；`:1175-1200` free root | D130 lifecycle composite `lifecycle.rs:20677,20990`、`:22131,22318`、`:22602,22636` prepare/commit；ordinary D90 root teardown `:21193-21198` | `vm.rs:4616` empty root；`:4693` active AS 拒绝；`:4718` hidden reservation；`:4766` corrupt attachment；`:3531` external supervisor branch 不随 root 释放。host fixtures。 |
| ASID switch、hart residency 与硬件 fence | `vm.rs:947-998` `preflight_asid_switch`；`:1004-1053` commit；`:1055-1065` wrapper；`:743-766` target-specific `remote_sfence_vma_asid`（平台调用入口）；`:1092-1118` mutation closure | `lifecycle.rs:8262-8309` AddressSpace identity 到 ASID/SATP 的 preflight；`:8314-8405` direct-output + commit/switch gate；formal scheduler implementation仍经此 lifecycle/VM seam | `vm.rs:4791` resident set；`:4835` single hardware edge；`:4885` prepare read-only；`:4969` active-ASID exhaustion。均为 host fixture，不是 RFENCE hardware integration test。 |
| `sfence.vma` / `fence.i` 的发布时序 | `vm.rs:1030-1037` 首次 target closure 与 fence.i；`:1098-1105` exact resident ASID shootdown；`:1108-1118` resident I-cache closure；map `:1711-1720`、unmap `:1909-1935`、protect `:2079-2086` 提交顺序 | SBI RFENCE RISC-V 实现位于 `vm.rs:739-766`；host builds 的对应 cfg branch 不提供真实硬件 ACK | `vm.rs:3870` 读取测试计数/last hart mask；`:4931` executable publication/first activation closure。host 侧计数断言只验证 fixture 所驱动的机制账本；未跑硬件。 |
| Live ASID 不覆盖、root/ASID 可复用时序 | `vm.rs:2301-2338` sparse ledger 扫描并跳过 live ASID；`:2343-2356` 仅释放 inactive/resident-zero 且 root storage 已空的 binding；`:1175-1200` root teardown | `lifecycle.rs:13508-13526` preflight + free root + ASID release；`:19034` reclaim preflight；`:22861,22966` release preflight | `vm.rs:3829` wrap-around 避开 live；`:4969` ledger 满拒绝覆盖；`:4983` duplicate ASID corruption 无 release effect。host fixtures。 |
| 页表权限、canonical VA 与 pool/table identity | `vm.rs:95-121` canonical/range helpers；`:113` `validate_page_range`；`:1310-1369` resident map validation；`:2419-2430` generation checked pool index；`:2848-2885` ASID/root association helpers | 由 `lifecycle.rs:7544-7782` 测试用 MappingRecord transaction 与 production initial map wrappers约束更高层 layout gate | `vm.rs:3588` canonical/overflow；`:3643` W+X；`:3683` pool reuse；`:3887` exact resident attachment PTE。host fixtures。 |

## 测试层级与 Atlas 注记

- `vm.rs` 内相关 `#[test]` 是 host VM fixture：基于固定数组页表和 fake resident/device identities，断言 PTE、ledger、generation、hart-mask 计数。它们不执行 SBI RFENCE，也不能作为硬件 fence ACK 证据。
- `vm.rs` 本次相关条目未见 `include_str!` / `include_bytes!` 声明；因此未列源码字符串断言层。`lifecycle.rs` 测试提供更高层 fixture 状态转换（如 `mapping_record_becomes_live_only_after_every_prepared_page_commits`），同样不是硬件集成测试。
- 本次未运行测试。目标 target 的具体硬件实现入口定位为 `vm.rs:743-766`，其被编译/执行或 ACK 成功仍需对应目标构建与硬件执行证据。
- 已按 Atlas skill 先执行 `project(open)`，再对 `vm.rs` 局部 `explore` 查询 mapping/unmap/protect/free_root/ASID/detach。Atlas Focus 的 Rust symbol queries 返回 `symbol_not_materialized` / local scope unresolved；这不是调用缺席结论。函数与调用行号随后按物理源码 `rg`/`nl` 核对，本索引不采用 Atlas 空结果推断。

## 范围说明

物理核对范围为指定 `vm.rs`、相关 production 接线 `lifecycle.rs` / `lifecycle_anonymous.rs`、指定架构文档与 roadmap milestone。roadmap 只给出 MM/PAGER 的里程碑归属；本文不推演未展开 task spec 的额外 contract。未运行 Cargo 或测试，未修改源码、docs、OpenSpec 或 Git 状态。
