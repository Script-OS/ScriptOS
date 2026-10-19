# 原 SYSTEM Native 初始来源事实（2026-10-19）

基底 `aca00f38b42abae969992ee1ac1ee20f6ed3578f`。这是 N5 后继主链的原输入事实与设计依据；没有实现 Namespace、PM 完整初始计划或动态普通进程 IPC，不关闭 F2、2.1、第7 healthy caller、DYNAMIC 或 M1。

## 实际事实

冻结的外部 Host Rust helper 调用原 `qemu_system_source_fixture` 与独立机器选择，内部校验原 Source、所选 consumer/provider revision、EntryContract object/id，并仅输出有限元数据：

- Required slot0 是 Process/ProcessSelf，Required slot1 是 Namespace/Namespace；没有 Clock。
- 原直接 content edge 的 slot9 选中 export0/executable0，alias 长度6。
- 该 RuntimeCode export 仅有 ordinal1 NativeElf 成员，原长度2872B。这是 provider 成员，不是新 Namespace consumer 已实现的证明。

原 offline metadata-v1 RC101，缓存缺 `curve25519-dalek-derive0.1.1`；失败原件保留，未下载或重试。独立生成的 lock41包除 helper 自身外均为原 Root lock65包身份子集，引用闭合。后继显式 aarch64-apple-darwin `--locked --offline` Host build 一次 RC0/11.751611458s，保存同字节 exe 运行一次 RC0/0.420794542s，TSV schema通过。

| 保存原件 | bytes / SHA-256 |
| --- | --- |
| Host receipt | 1888 / 77712ac63dbf172462e0ad70c8beeeda5e154c96427b4ec998bc208fb7c1ce33 |
| 实际/保存 exe | 3482704 / 238a5fffd906757fd57d313bfc4e633844ef0477fa985d6da5121f4e2da5ef06 |
| 实际/保存 .d | 12626 / 0d49c1cc9d597202f39628bfb31256023ea8db422c800df22b83cf53bcf753ca |
| 元数据 TSV | 308 / b9c7a6e750b2c8cd113edde68e80bd162a2af56afccbadeb99d790a93577d7cb |
| 独立 Cargo.lock | 8602 / 5d0a4e2028e2281f2159cfa2ede00f33c5f34b41c9c211701b0843e503596b3c |

原件位于该基底的 `target/evidence/m1-20261019/native-initial-consumer-v1/`，执行与清前/清后均经独立 review。仅两已结束自有 Cargo 目录清理94,253,617B；保存原件、global registry/git目标、根 source714/authority23/index2042/stash/backup保持。source714 hash 包含公开 tracked fixtures；agent没有结构解析或输出其 payload，不把它们与禁止读取的外部 opaque Source/raw/private handoff、keys 或 Guest argv/env/provision 混同。

## 后继实施边界

沿原同图拓扑、Action、Required 与直接 alias/export 选择，实现实际 `/app` 和 `/deps` 读取及正常终态 Close→D90。若重编实际 consumer，manifest对象/hash、signature、PackageRevision、SourceDigest及所有派生身份必须由原producer更新，不能声称bytes已变而revision保持。

当前 PM Start 仅接收 sole StartPermit Move，真实 cursor 为 Wait→Acquire→Commit；N4 已提供 Stage 机制但 Native consumer 尚未使用。完整 PS/Namespace 来源计划、PM 两端 Stage、真实dynamic current/table/uaccess及 Namespace provider/source/typed release 必须联合实施。主线时序不存在Ready等待child的环：Assembler实际Ready成功在普通launch之前；原Boot ledger在PM Started即进入Active，非等待普通child。此处是源代码事实，没有新Guest联跑证明。

运输方向收敛为原 Assembler 的一个共享 provider、自然释放的 per-view typed Namespace，借用/selector/metadata无Clock期限/wire/source bounds仍待精确候选冻结。完整合法内容路径最大canonical327B，拟复用现480B immutable Control Buffer；不按descriptor word方便缩为120B。operation_budget_ceiling为接口内单次cost上限，不按四次Snapshot或三次调用相加。所有原open父项和未覆盖的pending owner/client/bulk/Device/Unhealthy尾继续开放。
