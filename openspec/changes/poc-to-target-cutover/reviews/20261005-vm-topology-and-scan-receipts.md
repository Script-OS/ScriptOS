# VM 拓扑与债务扫描错误传播逐项复审（2026-10-05）

`30bddf99` 的三个 PTE alias 修复在同源 host 复跑中成立；另确认一个 P2：拓扑预检没有把已有 ASID root binding 计入表页归属。原 change 的 design Decisions 1 已拥有此要求，记录为其 [root-binding follow-up](../../vm-local-table-topology-integrity/followups/20261005-root-binding-preflight.md)，四项修复待办，不再建立重叠 change。正式 sealed root 控制拒绝该夹具，不能据此宣称用户可达或完整 D130 失守。

`a1976e33` 的扫描错误传播在隔离宿主核验中成立。后续分类器改动独立处理，本报告不签收它。下面按原 task 和 source/spec 列出 24 项；整体 OS 审计、启动后登录、shell、普通应用与 `/app`、`/deps` 仍未由本轮完成。

## 冻结和证据范围

VM 使用 `214a998b309db9a31ce74d59102784d153a40338` 的 554 个 tracked text 输入；`vm.rs` 与 `30bddf99` 完全相同，SHA-256 `ffbd26cc1ac671fad0748fe226480f89f732194ba9aada054e765e72f9fad125`。没有用并行文档 WIP 冒充测试源码。

扫描器冻结 13 个输入及 `a1976e33` diff/commit blobs；checker 与 baseline 在冻结时与该提交一致。后续共享工作树漂移另存，不作为已运行输入。实施方随后通报 `4f2a15ae` 分类器修复，该提交不在本轮测试基线中。

完整文本、原命令/日志、两个失败夹具准备过程、四项观察 patch、hash 清单和验证器保存在[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/vm-topology-and-scan-20261005/manifest.json)。归档保留可重构的源文本；没有保留本轮 host 可执行文件，也没有新构建目标 ELF。

## VM：原 task 与 16 项机制核验

| 项 | task/spec 与检查点 | 结论 |
|---|---|---|
| VT01 | 原 1.1–1.3；MM-1、D130、local/external authority | 原三项坏状态是 kernel-private 注入，旧审计的可达性限制保留；本轮也采用同一证据等级。 |
| VT02 | 2.1；`alloc_root`/`alloc_asid` 与身份 | 页表 exact generation 在 `page_index` 检查，ASID root binding 为现有独立事实；池元数据没有 root role，不能把 PTE 入边当成全部 owner。 |
| VT03 | 2.1；target active 与 resident | `free_root`/detach 先拒绝 target active，target resident 交给既有 shootdown；该检查不会自动覆盖被错误纳入树的 peer root。 |
| VT04 | 2.2；free 首个 effect 与 ACK | topology/no-leaf 完成后反向清 PTE，target closure 返回后才释放 storage；ASID 由原 owner 后续释放。新缺陷在前置归属判断，不是修改 effect 顺序的理由。 |
| VT05 | 2.2；同根重复/环 | BFS 的 `seen` 在进入 child 前拒绝重访；队列上限为 `POOL_PAGES`，环和同树多 parent 都在首个 effect 前拒绝。 |
| VT06 | 2.2；Sv39 深度/leaf shape | 非 L0 leaf 拒绝，L0 non-leaf 拒绝，非零 invalid entry 拒绝；不递归接受第四层。 |
| VT07 | 2.2；树外 non-leaf 入边 | 对每个已 allocated 且不在目标树的 parent 扫描，引用 seen child 即拒绝；原跨根 PTE subtree alias 覆盖成立。 |
| VT08 | 2.2；external supervisor branch | 仅 target root 的已验证 seal slot 作为 opaque entry；不遍历 external backing、不把共享 supervisor 当 local alias。正式 authority 见 address-space-and-memory §2.10.0。 |
| VT09 | 2.3；attachment/data alias | free 重查所有 attachment 结构并拒绝目标 table 的 reservation/live leaf；detach 保留 canonical leaf/ledger 对账。data-page alias 不等于 table alias，合法 resident alias 回归通过。 |
| VT10 | 2.2–2.3；detach commit 最终重验 | count/hash 在 prepare 和 commit 首个 effect 前再次调用同一 topology check；prepared identity、ASID、active、resident、count/digest 随后逐项检查。 |
| VT11 | 2.1、2.3；未绑定 abort | `free_root` 接受合法新 root 无 ASID 的情况，跳过不存在的 closure；现有 fresh-root/no-ASID 与宽树容量回归通过，不能用强制全部绑定解决新缺陷。 |
| VT12 | 2.1、2.4；预算/正式 ELF | 新检查使用 pool 长度 scratch，无持久 ledger、wire 或 profile 扩容。实施收据记录 topology frame 592、count/hash 4,208、bootstrap 63,184/65,536 和 51 S1 root 最大 425,232/507,904；本轮只核收据与源码，未独立重算原 ELF。 |
| VT13 | 2.3–2.4；既有回归复跑 | 默认 VM 61/61、C4 VM 67/67 在 coherent 副本实际通过。四项新观察 4/4，合计 132 次测试执行、71 个唯一测试；观察通过表示坏行为得到复现，不表示修复通过。 |
| VT14 | 2.1–2.2；ASID root 引用遗漏 | `verify_local_table_topology` 只检查 PTE 入边，`asid_slot_for_root` 仅用于 target。active peer root 被作为 child 时 prepare 成功、free 使其 stale，peer active 仍为 1；原 storage 可在 generation+1 重用。inactive resident peer 同样 stale、resident=1 留存，两者 target closure hart mask=0。确认原项目尚未覆盖的 P2。 |
| VT15 | 1.3、2.4；两个边界控制 | 已采用 seal 的同类注入在 prepare/free 返回 Corrupt，PTE/meta/closure 无变化；未注入的独立 active peer 在 target free 后继续 allocated/active。没有真实用户入口、完整 D130 lifecycle、guest RFENCE/SMP 的新执行证据。 |
| VT16 | 2.5；原完成清单与待闭合项 | 原 8/8 checkbox 为实施方已完成声明；本轮限定接受原三项 PTE alias 修复，root-binding 缺陷归原 change 的 follow-up，独立复审不签收整个 root-reference 要求闭合。原清单与历史观察不改写。主线 `vm.rs` 未由 root 修改。 |

原清单逐项结论：

| 原 task | 独立复核 |
|---|---|
| 1.1 | owner、root/ASID 与外部 seal authority 已核；新增 root-reference 边界见 VT14。 |
| 1.2 | 原三项观察与新拒绝回归源码已核，61/67 VM 实际复跑；旧观察保持历史证据。 |
| 1.3 | 私有腐化/机制/用户及 D130 的区别已核，没有把 host 计数升级成生产验收。 |
| 2.1 | 有界 preflight 与 bound/unbound consumers 已核；原 design 对 root/ASID facts 的要求仍有遗漏，不能签收整体闭合。 |
| 2.2 | PTE duplicate/cycle/depth/outside-incoming 与共同 detach/free 路径成立；原范围内的 ASID root reference 尚待修。 |
| 2.3 | 既有正反项的源码和 61/67 收据成立；四项新观察不写回生产测试。 |
| 2.4 | VM 实际复跑；实施方 D130 15/15 与正式 ELF 数值仅作转引收据。原无 RUST_MIN_STACK 的 host 栈溢出已在收据中披露，没有新 guest/SMP 或完整 C4 代签。 |
| 2.5 | 本轮 strict、链接、证据及自有 Cargo 清理另留原始收据；生产 diff 与 peer 原任务正文不混入 root 提交。 |

## 扫描器：原 task 与 8 项核验

| 项 | task 与检查点 | 结论 |
|---|---|---|
| SC01 | 1.1；冻结原 12 类和调用点 | checker/baseline/正式 caller/原提案收据 13 输入冻结；`a1976e33` diff 没有改 threshold、pattern 或 scope。 |
| SC02 | 2.1–2.2；`rg` exit 0 | 单个 PID match 在 default/details 按原 baseline 正常返回 0，expect-zero 返回 1；正常命中仍保留债务语义。 |
| SC03 | 2.1–2.2；exit 1 无匹配 | default/details/expect-zero 正常完成；不把合法 no-match 当扫描错误。 |
| SC04 | 2.1–2.2；exit 2 空/部分 stdout | 三种模式均返回 2，保留原诊断与 category/status；stdout 空，部分命中不会成为该类 CLEARED 或整体成功。 |
| SC05 | 2.2；真实权限失败 | UID 501、mode 000 `.rs` 文件、实际 `rg`，default/details 均 RC2、stdout0；EACCES 与类别诊断保留，fixture 恢复并删除。 |
| SC06 | 1.1、2.1；正式 caller | formal verifier `set -eu` 直接调用 checker，子脚本非零会停止门；本轮静态核调用点，没有重跑整个 formal gate。原真实 default/details 超限 RC1 收据不解释成扫描失败。 |
| SC07 | 2.2–2.3；失败和实际次数 | 初次 11 次 shim 原输出保留但未保存逐条 RC/时间；随后 hash mode-000 fixture 触发 harness PermissionError，真实 rg 尚未启动。修正准备顺序后完整记录 11 shim+2真实权限检查。实际总数为 22 shim+2真实=24；完整元数据集为 13，不能将 13 写成总执行数。 |
| SC08 | 2.3；后续分类器范围 | a1976e33 的 4/4 原任务在限定错误传播范围接受；后续 checker/baseline 漂移及分类器修复另项处理，本轮不签收 lowered baseline，不勾 C5/C6/C7。 |

原四项清单：1.1 对照 source/diff/frozen caller 完成；2.1 在已测试模式保留错误状态；2.2 宿主 13 条完整记录及 11 条初次原输出支持限定验收，真实余债运行采用实施方原日志；2.3 strict/链接与归档记录完成，后续分类器单独复审。

## 执行失败、归档与后续

VM 有四次编译尝试，RC 为 0、0、101、0。第三次仅隔离观察 patch 在 no_std test module 中使用四个未限定 `println!`，改成 `std::println!` 后完成观察；保留失败日志及原 patch，已通过的 61/67 不重复执行。最后还原隔离源的 VM bytes，主线从未改动。

本轮执行三个 OpenSpec strict（原 VM、扫描错误传播、umbrella），保存 argv/RC/输出。归档验证包含全部 member SHA-256、VM 132/71、编译失败/成功、扫描 24/13 及 strict 收据；清理仅删除本轮自有 Cargo target 和已归档源副本，保留正式签名/目标工件与他人 WIP。

实施顺序仍为已确认审计项修复、独立复审，再推进正式用户激活、shell 与 ordinary app/deps；本报告不给尚未运行的链路盖章。root-binding follow-up 由原实施协作接手，root 交付原 change 内的限定待办和可重构证据。
