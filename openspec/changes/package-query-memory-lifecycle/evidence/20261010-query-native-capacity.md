# Native query 容量恢复：2.2a

本片完成真实 SYSTEM Native 正向容量场景。`2.2a` 可勾选；完整 `2.2`、`2.3` 的取消、unknown、超期和后续生产集成仍开放。

## 实现与范围

新增专用 `scriptos-package-query-capacity-probe` caller，复用原 Assembler 的 provisioning、`assembler_catalog`、`boot_invocation` 和唯一 AnonymousMemory stream。场景 producer 仅替换 SYSTEM Assembler ELF；NORMAL 与原产品入口不变。没有新增产品 feature、authority、资源配额或恢复通道。

原 MM 请求 1/2 获取 catalog/raw windows 后，3/4 Reserve、Commit 512 页（2 MiB）。原 preparation/source 读取完成后，运行原 Package 输入 checker；每次真实 Package Start 前填充 owner window 为 A5。仅 exact provider `ResourceExhausted` 且原 terminal/owned Close 成功才允许读取 owner window；任何 transport、custody 或未知结果立即走原失效出口。Decommit 压力后，在同一 reservation 上 Commit 64 页 scratch，再运行完整原 checker，最后 Decommit/Release 并调用原 machine Ready。

MM client 存放在 wired static 中，单线程使用；每个请求最多 64 次原 poll。payload 借用在 Decommit 前结束。失败保留 client，不以 Drop 或新 request 消解未知状态。

## 实际结果

| 验证 | 实际结果 |
| --- | --- |
| 当前 Host63 | RC 0，355 passed / 0 failed / 0 ignored；session 97443，chunk ac24c1 |
| 场景 producer36 | RC 0，原 20 calls / 17 artifacts；session 52931，chunk 9f0baf |
| Native13 + kernel51 + bootstrap + restore-prefix + HS | 原门通过；restore-prefix SIZE16 反例仍拒绝 |
| QEMU/GDB | RC 0，631.467480417 s；session 66555，chunk a9556f；timeout 仍为 1800 |
| 源码/严格 Ready 读回 | 636 scoped sources、67 bound inputs、21 原 reducer events；RC 0，chunk 873e5b |
| 公开 wire 解码 | 675 rows；RC 0，chunk 6fed75 |

公开 trace 完整 SHA-256：`08a24cdff08b8649072801c85f4b67f5e747b8ff0ac631a7345a2bb053b84e18`。50 个观测 Invocation 均 exact Take/Close，45 个被这些 Start 引用的 Snapshot 均 exact Buffer Close。另 378 个 Package 启动阶段的 Snapshot Close 单独分类，不从未筛选的 Start 推导 absence。

嵌套 MM Commit request 93 经 canonical Pending 后返回 `CapacityExceeded=5`，其原 Close 为 event 342；同一外层 Package Invocation 返回 `ResourceExhausted=4`，event 345 Close。用户返回帧捕获的完整 8192 字节 owner window 全为 A5。压力 Decommit 与 64 页 recommit 均成功关闭后，同一 endpoint、同一 owner Buffer、同一 ReadRecordRange 业务参数得到 Success（event 478）；deadline 不参与业务参数等价比较，各 child end 仍核同 epoch 且不晚于 parent end。Assembler MM IDs 1–8 全部最终 Success，同 ID Pending replay 保持参数并逐次关闭。

完整查询成功由实际编译 caller 调用原全输入 checker、后续 Decommit/Release 和原严格 nineReady 共同证明。wire 解码本身只证明观测的公开协议关系；没有从私有 allocator 状态或 Ready 单独推导恢复。

## 门、失败历史与身份

原 SYSTEM driver只作两处场景定位修改：显式 R 路径、精确场景 producer 路径。原 source/artifact/ELF/Ready reducer 和预算检查保留。公开 hook 仅按 delivered ELF/live16 与原 Rust-derived TrapFrame 读公开 Start、Snapshot、Take、Close；不写 guest 状态。

producer34 实际 RC 1：派生 producer 的 inventory 使用外部 `__file__`，遗漏原 R build entry，产生 635/636 不同源；v2 恢复精确原 inventory entry。producer35 实际 RC 1：新增 test bin 改变 Cargo 清单摘要，原 Audit sort source binding 拒绝。重新核完整十项 Audit source closure，package/dependencies/features 均不变，实际 Audit ELF35 与33字节一致；只更新 `formal-native-sort-bounds.py` 的一个 Cargo SHA literal。递归边界、type/symbol selectors 和全部限额未变；producer36重新通过原门。两次失败及清理回执原样保留。

独立 decoder v1/v2 均为 UNRUN 候选。Root 全读 v2 后，在独立副本纠正正向场景不得要求原 failure frame、catalog request offset 0 合法、provenance range 不套 record 上限，并实际执行；候选、差异、最终 reader 和实际结果均归档。

Host63、producer36 与终态 driver 均绑定当前 636 源码。旧 Host33 元数据属于历史 A3d5/Source633，不作为本片 Host 结果。原历史 archive 未改写。

## 证据与磁盘

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/package-query-memory-lifecycle/evidence/20261010-query-native-capacity-manifest.json) 将每个当前逻辑 payload 绑定到本片归档或已提交历史归档的 exact size/SHA/mode 成员；两份 archive 均逐成员全读、核 exact member set、gzip CRC/EOF 与零 tar tail。实际 68 个 Native proof host dependencies 的原路径与 retained bytes 关系也包含在 manifest。

本片归档包含 1949 个新成员，3627 个逻辑 payload 中 1534 项复用历史 exact 成员。完整 gzip 为 68,545,416 字节；初次单片超过原 40 MiB 上限的 RC1 保留，随后按原上限拆成两片，连接后的完整 SHA 与原 gzip 一致。实际拆片 reader RC0/session17101/chunk60dbd0，见[reader](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/package-query-memory-lifecycle/evidence/20261010-query-native-capacity-archive-reader.py)。独立只读 review v116 亦确认有限 2.2a 链，未发现新的本片问题；其允许输入范围不代替 Root 对全部 proof bindings 的验收。

三个本片独占 Native target34/35/36 均在保留实际产物、compiler receipts、proof inputs/outputs 与 fingerprint metadata 后清理，共回收 4,801,805,091 字节。stopped raw disks 留在 E，归档仅保留其完整 facts；没有加入 100 MiB disk payload。其他任务目录和 reviewer 产物未清理。

该场景不代签取消/unknown 的 Native 分支、普通 Assembly/Start、MM Prepared、F1/F2、登录/shell、`/app`、`/deps` 或完整 M1。
