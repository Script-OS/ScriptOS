# lorefs 分支根恢复接缝复审（2026-10-04）

本轮确认一个 P2：`d18dda62` 的 `FsBackend::new(repo).bootstrap()` 总从本地默认 `main` 取树，即使传入 Repo 当前分支为 `s1`；下一次成功写入却发布到 Repo 的 `s1`，使其丢失原有条目。两个控制路径正常，缺陷由重建时的分支选择不一致触发。

该问题属于已有 [legacy-lore-rollback-publication](../../legacy-lore-rollback-publication/proposal.md) 明确包含的相邻 bootstrap/root 接缝，不重复立项。本聊天没有修改产品实现或原 task。实现方随后在 `c27b12a5fece00d9c18b1e002d365869e226732e` 提交修正；独立 host 复验确认恢复、后续写入及三处读取失败的本地发布顺序。**此结论不证明正式 OS 已能登录、进入 shell、运行普通应用或实际提供 `/app`、`/deps`。**其当前出口仍见 [M1 逐项审计](20261004-m1-login-app-chain.md) 和原 C5 projects。

## 输入与复验范围

基线输入共29项，其中15项为 crate 源码/清单；源码、Cargo 清单和项目 lock 均取自提交 `d18dda62a96fbca4ca546a6356b5c0cf600d6521`，设计上下文保存当时工作树字节。修正副本另冻结12项源码/清单，其中5项当时有尚未提交的修改。它们包括库源码、原测试文件与三个 IPC 协议源码；本轮仅编译库，不运行原测试或 service bin。

补充合同快照20项含 Message ABI、五个 change 的 proposal/design/tasks、当时 rollback evidence，以及三个已提交修复的实施记录。最后另保存 `c27b12a5` 的五项收据。四组快照有重叠，不能相加当作唯一输入数。旧的中间 evidence 曾写 adapter 尚未实现，最终提交已更新；历史读取和最终提交均保留，不把旧文字当作现状。

修正副本中的库7个源文件、原 crate manifest 和测试字节与 `c27b12a5` 全等；三个协议文件中 `service_store.rs` 仅导入列表换行不同，current-branch handler 字节全等，完整差异与 SHA 见 publication-comparison。冻结字节为行号和判断依据；当前共享工作树后续变化不自动获得本轮验证。

## 按 task/spec 接缝逐项核对

| ID | 原合同与实现接缝 | 结论与证据边界 |
|---|---|---|
| LR01 | root-provenance：只有成功根发布获得身份；`store.rs:175–216` | 普通 commit 保留 `tip.fs_root`；`commit_fs_root` 在对象与 commit 写入成功后更新它。根身份由分支元数据提供，文件内容即使形似树也不获得身份。未再引入 history 扫描或第二根表。 |
| LR02 | root-provenance：fork/create 继承已发布根；`store.rs:256–279` | 分支创建复制原 BranchTip，switch 只选择已存在分支；snapshot 的 tree/tip 可沿此合同继承。branch-create 成功后 switch 失败的效果与 IPC unknown 不由本轮假定为零。 |
| LR03 | rollback task 1.1 / 相邻 bootstrap；`fs.rs:369–392` | **确认 P2**：旧 constructor 的默认 main 被当作恢复目标，却未重绑定 Repo 当前 s1。修正使用 required、fallible `FsStore::current_branch`；不强制把既有 Repo 重置为 main。 |
| LR04 | rollback task 1.2：候选验证后发布；`fs.rs:385–392` | current 查询、按名 root 查询、exact checkout/parse/namespace 校验全部先完成，随后仅本地赋值 current/tree/tip。三个受控读失败均保持原本地视图和 Repo root；清除故障后成功恢复 s1。 |
| LR05 | rollback task 1.4：下一写入与同 backend 重建 | 修正后 s1-only 与 after-rebuild 在第二次重建后都可读；main root 不变，回到 main 看不到两个 s1 条目。这里复用同一内存 Repo，不是重新打开磁盘或掉电恢复。 |
| LR06 | rollback task 1.1/1.2：目标 root 可在切换前读取；`fs.rs:600–610` | `branch_root(name)` 与 `checkout(revision)` 不需切换。rollback 完整验证局部候选后才调用 branch_switch，成功后没有剩余可失败读取，不依赖可能失败的补偿切换。 |
| LR07 | rollback task 1.3：坏树/缺分支/正常双向切换；`fs.rs:655–665` | parse 后仍执行 namespace 校验；零根代表空树，已发布非零坏根明确失败。实现方原回归覆盖列于最终 receipt；本轮没有重复计为自己执行的原测试。三处 bootstrap 读失败由独立 observer 实跑。 |
| LR08 | root-provenance / retained root wire；`service_vfs.rs:184–212/295–322` | root 使用共享 I/O 区 offset 0 的32字节，Message 只回状态，避免把 hash 塞入 payload `[8..40]`。树/checkout 按既有 I/O 上限约束；静态检查未发现本次修正破坏原数据面。 |
| LR09 | rollback task 1.4：实际 current-query producer；`service_store.rs:747–766` | `CMD_CURRENT_BRANCH=11` 在运行和退出等待两处 dispatch 接入；状态占 `[4..8]`、长度占 `[8]`、名字占 `[9..9+len]`。producer 在 copy 前拒绝空名及超过23字节的名字；23时结束位置32，符合真实32字节 payload。 |
| LR10 | rollback task 1.4：实际 current-query consumer；`service_vfs.rs:214–239/475–490` | 先核 store sender/opcode，再核成功状态、1..=23字节长度，最后校验 UTF-8。实际 retained tag 来自4字节并经 lossy UTF-8 转换，最多12字节，当前23字节回复预算容纳它；这不扩展旧分支标签的截断语义。 |
| LR11 | rollback design：失败和 owner 边界 | host 注入均发生在切换前。query/root/commit 分别是 RPC；没有 operation/epoch 或跨客户端原子性证明。已应用 switch 却遗失 reply 的结果未知，不能因 Err 声称零效果；不增加重试/补偿 manager。最终 evidence 已明确这些限制，不能由 host PASS 抹去。 |
| LR12 | root-provenance Impact / 正式 C5 VFS | `BranchTip.fs_root` 与 retained RamBackend 均是内存状态。本项 exact root 标识不与 C5 durable Head、授权 subtree、Workspace fork 冲突，也不代签它们。正式恢复、并发 owner 和 `/app`、`/deps` projection 沿原 C5 验收。 |

## 实际观察与依赖核对

冻结旧库观察：重建后 FS current=`main`、Repo current=`s1`、tip=main root；write 返回 Ok，main root 不变，s1 root 被替换且 s1-only 丢失。控制一省略重建，s1-only 保留；控制二显式 rollback(main)，后续写入落在 main 且 s1 root 不变。四条输出来自一次 host observer 进程，不能称为四项原 Rust 测试。

修正库一次 observer 输出五条：正确恢复 s1、下一写入和第二次重建、current/root/checkout 三处错误不发布本地视图且可重试恢复。错误 observer 用 FsStore 包装真实 Repo，只在指定读点返回错误；没有伪造磁盘、IPC peer 或 transport unknown。

首次辅助 workspace 重新 generate-lockfile，选择了六个不同于冻结项目 lock 的 package 版本/校验和。这两次初步 observer 仅作为探索记录保留；之后分别从冻结项目 lock 开始重建旧库和修正库。Cargo 为单 crate workspace 剪去无关项，所得11个 package 的 name/version/source/checksum 全部匹配冻结 lock，再执行两次 observer，仍获得相同的4/5条结果。**最终判断使用这两次锁定依赖的复验**。辅助 workspace 不等于完整原 workspace gate；registry 源码、compiler 和标准库完整字节未随证据归档。

本轮记录14条成功的构建/链接/执行相关命令，包括初步8条和锁定依赖复验6条；共4次库编译、4次 observer 进程、18条输出，其中最终复验9条。另6条 strict OpenSpec 命令通过（五个 change，最终 rollback 文档更新后再核一次）。**原 Rust 测试0项、service bin 编译0次、guest IPC/QEMU/签名盘0次**。实现方的 host disk5/E1 6/FS14与 RV64 service check 是其收据，不计为本轮执行。

准备阶段源快照漂移保护曾中止，最初 `--locked` 辅助构建因 lock 需剪裁退出101，后续路径定位有两次不存在文件读取；记录在 preparation-notes。这些不是 OS 断言失败。默认原项目 Cargo.lock 与产品源码均未改。

## 交付与当前状态

证据包含四组原始输入、索引、原 stdout/stderr、两个 observer、执行脚本、依赖比较、最终提交比较及 Luna 的时序校正清单。Luna 只核机械事实；最初 ccd219b 探测中的 `known_revs` 与 d18 详细采集时的移除已明确区分。

根身份项目已在 d18 提交；恢复/rollback 项已在 c27 提交并取得本轮限定复验。导航同时更正本聊天早期登记的 network RX、MMIO owner、节点全集与两个 lore 项状态，依据各自提交收据，不重新跑其验证，不勾选 C5 apply 或改另一聊天的设计/实现。历史审计报告保留原日期状态。

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/lore-branch-root-20261004/manifest.json)记录实际证据字节。执行以下只读核验可检查归档，`--current`另列当前漂移，不重新编译或跑 guest：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/lore-branch-root-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/lore-branch-root-20261004/verify.py --current
```

本轮独立编译目录及 observer 可执行文件在取证后清理；保留源快照、日志、lock 和执行时 hash，不永久保留 rlib/binary，也不清理其他任务的缓存。整体 OS 审计继续。
