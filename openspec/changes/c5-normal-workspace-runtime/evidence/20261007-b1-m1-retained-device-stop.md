# B1 2.5.5 retained Device Stop 恢复选择

父提交：`a878ed2a90aed48d63010f17bbaa4aab41042dd9`。继续原 device-retry 的第二个 P1，不新建 change 或回收 owner。任务与完整 M1 联合验收仍开放。

## 更改前的原调用链

原 production Device 回收每次从 ledger Term 升序重新聚合 window/quiesce/attachment/pin/release/closure。A 已 Stop pending 后，后来较低 index 的 B Term 能抢到新 selected；原唯一 transport journal 对 B request 正确拒绝 ProviderDead，Active idle 尾门随即停机。Release pending 也会被新 B 的 quiesce 分支抢先。独立 source review SHA `36c83c95733ef1a1b035f20b834ac11d65e95064d121302d284af88377230338`，没有实际 native/guest reproduction。

原 `begin_device_lifecycle_revoke` 在调用 transport Begin 之前已 mint operation、发布 Device/Wait terminal 与 future wake、提交 Revoking。foreign Stop 检查因而晚于本地 effects。该门应在 preview/mint/effect 前重验原 transport admission 与 Idle/exact retained request，保持原拒绝结果。

## 原事实与恢复前置

只从 Slot 读取原 Stop `(request, begun)`；以原 Device binding、Revoking request、quiesce grant 和 driver/exit 重验目标。production 仍核 exact ledger Term、Life Term、IPC closure、generation 与 Device reclaim requirement。后来 B 的候选延后到 A journal 被原操作消费后处理。begun=false 恢复原 Begin；begun=true 且未 quiesced 恢复原 Quiesce；已 quiesced 仅重试原 Release。missing/stale 原目标不能退回新 B 工作。

Release 重试保留 A 的窗口、quiesce、attachment、pin 已闭合前置，并经过原 Device stop/source-destroy 门。后来 B 的资源不会改写已准入 A 的 stage，也不得要求先执行会撞原 journal 的 foreign gateway 操作。没有持久 cursor、额外 owner 或宽化的 status 分类。

所需有限 host 控制应在同一 Life/Objects 中实际 StartCommit 两个 driver、mint 两个 Device、共享一个原 generation owner。覆盖三阶段 pending、后来低序 B 的候选选择与零 effect foreign admission，以及原 request 重试后的 B 恢复。有限 fixture 不等于 ledger/D90/Ready-MM/production idle 或 RV64 ingress/guest 联合运行。

## 本片实现与实际控制

原 Slot 的 retained_stop 只读原 request/begun；preflight_retained_stop 联合 binding driver、原 Revoking request、exit、quiesced 及原 stop 门。production 在 exact Term/Life/IPC/Device requirement 校验后优先该目标；missing/stale 目标拒绝，不退回 B。Release 重验原 A 的 custodian window/pin 与 driver attachment/quiesce 闭合，并经原 source destroy/Release tail。begun=true 的 Quiesce retry 不重发 Begin。原 Begin 的 private transport/Idle-or-exact-journal admission 已移到 preview/mint/local effects 前。

同一 Life/Objects 实际执行 Launch50/package30/assembly60 和 Launch51/package31/assembly61 的 StartCommit，mint 两个不同 driver/Device，使用单 Slot。A 为较高 slot，先在 Begin unknown、Quiesce ResetPending、Release ResetPending 中各进入原 WouldBlock。后来的低序 B/A ordered boundary 流通过 production 同一只读 helper 选 A。wrong exit 被拒绝；foreign B Begin 的 preview/publish 均为零、source 保持(0,0)、Device仍Live、无HS调用；原 A 操作20完成后 B 才使用21并完成。这验证了 selector 与原 owner local-effect 边界；driver/exit 是 finite 后来终态输入，没有执行 ledger D90/IPC 或 production aggregate。

最终两项单因素 counterfactual 各只改一处产品函数体，保持最终测试与 caller 字节一致，665-local compiler 输入均只 gateway 文件不同。selector 改回原 canonical quiesce/release 投影后，实际 RC101，first-Some 为 B slot0/exit71/device0，而 expected A slot1/exit70/device1。仅移除原 Begin admission 前置块后，实际 RC101，B preview/publish各1、source变(MAX,Terminal2)、Revoking operation21，展示实际本地 prefix effects。每次构建/保全后都恢复 exact green 字节。两项 red 都在 Begin 分支首次失败，不冒称 red 已执行后续两个阶段；最终 green 实际通过全部三个阶段。早期 selector-red-v1 与 green-v1 是开发控制，最终 pair 以 final labels 为准。

M1 full host：1194 passed / 0 failed / 4 ignored。actual artifact 54,194,216 B，SHA `f95f0022797f682866b4c1bc4d2cb35a1bef3100036e28950620bf39968f53f2`。原 JSON target SoS rlib fresh=false：23,183,298 B，SHA `b50c8415590768617a12fa2df5cba766f4c33a16333b0bf4081d7dab8d811b44`。两者 22-primary manifest SHA `721ff79b3d3be4691cac13b628bd0834d537d24bf9b89bd2f7950cde7147e4c1`，665 compiler manifest SHA `4795f4473468700febda30f28d591810f846dcf583c466bb233519a53b3472e3`；本片两份 Rust 与最终两次构建快照字节一致。任务附注和本证据在构建后补写。HS 没有更改或重新编译。

metadata union 保全343份 raw depfile/fingerprint、1036份引用内容，manifest SHA `6b8afa4ba353b27810f40bbcbc67c44c16f35a94dc7ff65b44636e123a0652ae`。SoS 18 stack-size sections，SHA `f5cd5b0bc64070bd90a45b1ceb2d077ed8d08a81033921d2dc324aca38d8ece5`；这不是单process完整读入trace、ELF调用栈界或native运行证明。清理 owned retained-stop-target 537,696,929 logical bytes，保全在前；immutable内容3529 hardlinks避免重复454,342,782 logical bytes。未改写 live source、其它agent target或冻结源。

本片保全原恢复选择与前置拒绝修复，不关闭2.5.3/4/5/device-retry。实际 ledger/D90/Ready-MM与production Device Stop→完整idle→survivor、Unhealthy terminal pending/MM retirement、完整SYSTEM9/NORMAL4 producer、双VM guest等原验收继续开放。

[冻结归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-retained-device-stop.tar.xz)：35,597,920 B，SHA `69c20b031d849452a9f748ea3fad1a1d0e558df63006ca37ac647e77f94678e9`。5447 payload files、3638 content hardlinks；manifest SHA `27f24f3ef3c7cf15d15e5e0a657c9aa0a15d4657836a22f041fc35602423966e`。顺序读/hash所有regular members，再核每个hardlink的此前已验证bytes/SHA/mode目标，无环或未验证目标。四个final binding对应actual artifacts均保全；其余开发snapshot/log仅为诊断，不承诺缺失executable可重放。解包后对照binding的相对路径/SHA执行exact host test；重建recipe的绝对workspace依赖路径须相应提供。
