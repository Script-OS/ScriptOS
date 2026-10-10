# C4 审计修复与出口复核（2026-10-03）

本记录接续 2026-10-02 的初始审计；旧 review、task/spec 表及失败轮保留其当时输入，不作为当前状态。本轮已完成修复、最终输入与故障联合验收、Git 证据归档及权威状态回填；C4 phase exit 达成。

## Repair scope

F1 的正式门证明文件已纳入 Git；F4 的 Package 非 catalog 成功历史沿原 raw reader 核完整 candidate/winner/claim/对象闭包，未新建 verifier；E1 的真实 committed-capacity 对照揭示并修复了容量 sentinel 的错误分类。并行 durable 测试只修 fixture 路径的唯一性。F2 改为检查原 caller frame 的成功返回、exact root/generation 和提交后 ledger；F3 随本次联合判定同步当前入口。

补验收确认了新的 inactive Unhealthy idle 缺陷：assembler 在全部 Ready 后退出，PM 的长 SleepUntil 已没有可唤醒 source，原 dispatcher 又等待 PM 先终止。修复复用精确 PM StartFact 与原 D90/Wait/publication 事务，在原 inactive tuple 的只读预检后提交 PM barrier，再沿原十一根 terminal dispatcher 完成回收。未修改健康 idle、预算、first cause 或正式 ABI。

## Final input and normal consumer

`clean-normal-final-gate-01` 在 fixture checkout `d2c590e861d78e4c147c3f89b8f4504f3a5043f8` 完成官方 `verify-formal-abi.sh`，RC=0；tracked tree 前后 clean，624 个受跟踪 crates/根清单输入未变。kernel formal host 1092 项通过；完整 ELF 栈门保留 kernel bootstrap 63184/65536、runtime 最深 425232/507904、Package `_start` 115856/131072 bytes。没有抬高预算。完整命令、原日志、13 ELF 的身份与复制 receipt 留存。

最终 signed raw SHA-256 为 `61dd55e07867dcef43151733bef1b0f9fc4630b353bea5540aae901fe7a0a798`，100663296 bytes；kernel 为 `8ab95be0a6c89033a4de6741f0d6424b1afc9d81c9476ee06092c2141d6ad8af`；boot 为 `76b18fecb43457f0c923f5a808534295a9af18cb507fbc4478f847640c07beaf`；profile 为 `c620fc87905694e505c2be577ddfc7bbc0285c19bceaf49ebc784f303a7b1dd0`。

最终 kernel 与先前修复基链 `02309cae…` 的完整 ELF SHA 不同。三方对照最终 gate、先前 kernel 和新 type-size ELF：三段 PT_LOAD 的原始字节、header/segment 属性、`.text` 与其余加载内容完全相同；仅 flags=0 的 `.symtab/.strtab` 内部 `.llvm` 符号名不同。此前对照时两 checkout 的 628 个受跟踪 build/source 输入也相同。类型 helper 的 debug/normal 两次构建 RC=0；DWARF 只作类型说明，生产地址始终取实际交付 ELF。随后只加固两个外部 Python observer，不改变任何 Native source/产物；每轮冻结实际脚本。不得把相同加载字节写成完整 ELF 或 raw 镜像相同。

最终输入独立运行 `consumer-final-new-02` 与其 `run.raw` 的 `consumer-final-restart-01`，两轮 RC=0。直接观察 PM-first、十一根唯一 Ready 成功回复及提交、CryptoReady deposit、下一次 restore 的 healthy/Active mask=2047，以及 assembler 原 `prepare_inputs` 返回 Ok 后、scratch 释放前的实际读取。104B Identity reply 为 absent Head/sequence 0/users 0；396B preparation 为唯一 normal workspace、2 actions/2 nodes；其 SHA-256 为 `5ea0367d3e47c2d012c0bdb4d16ccb02070b3909a44d3a00a0a3c243b3f4c94a`，随后 assembler Ready 已提交。

`store-final-comparison.json` 的五次原 mount observer 均 RC=0、输入前后 SHA 不变，17 项比较全 true：pristine → raw Ready → assembler Ready → 新盘完成 → 重启完成的 anchor 为 19→20→22→22→23，session 为 1→2→2→2→3，unclean 为 0→1→1→1→2。Head 在 sequence 22 出现；重启的 Object/Ref roots、Head、396B record 全部不变，最后事务 RecoverOpen。两次消费者的 preparation 与各自原 mount 保存的字节相同；Identity 始终无用户。新盘 `-01` 因 profile 路径错误在 QEMU 前 RC2，原失败目录保留。

## Task and spec coverage

| 条款 | 完成证据及实际范围 |
|---|---|
| 5.1 合同/catalog/provisioning | 原共享 wire、独立 trust binding、官方双次 profile 重现；最终 11 root ELF/profile 与前次正常基链逐字节相同。 |
| 5.2 domain/MM/bulk/容量 | 四 domain/staging 的原合同及 adapter 拒绝；原 allocator/commit 的容量正反例，以及原 ObjectPut COW 图 45 次 256KiB 成功后实际耗尽，失败无 image/anchor/ref 改变或成功 receipt。后者是 host 持久模型，不是实际 Block 满盘实验。 |
| 5.3 Package history/current trust | 修复 change 的非 catalog Published/Existing 缺 claim/index/fragment/content 与完整成功对照；从原 COW image remount 的组合 proof；当前 catalog 的签名/epoch/profile 拒绝保持独立。真实正常 Entry 已通过最终 generation。 |
| 5.4 Identity/Credential | 原严格恢复、关联一致性/Secret 清理 host 证据；本次直接 no-user 消费和两个真实 root 退出。没有认证或默认用户。 |
| 5.5 preparation/Head/unknown | 原 receipt、CAS、幂等、unknown mutation 只 reaps 原 invocation 的 adapter/COW corpus；最终两次实际消费者与同盘 Head/record 幂等闭合。 |
| 5.6 Native/artifact/预算/debt | 干净检出官方 host/cross/ELF/debt/sign/raw gate RC0，实际调用图按原预算通过；类型和产物身份单列，不复用故障 Cargo 缓存。 |
| 5.7 同链正常验收 | 最终 signed input 新盘/同盘重启、五个精确磁盘快照与两次真实消费者，全 RC0；提交后观察替换入口计数。 |
| 5.8 坏输入/权限/取消/winner/持久点 | 初审逐项列出的 shared/service adapter、Package/Identity/Credential/preparation 原 raw Write/Flush cut 与 reply-loss corpus 保留原层级。实际签名字节单 bit 负例经原公钥验证 0→1，并在 HS protected-store 拒绝；最终持久页 digest 单 bit 负例原 anchors CRC 保持，host 原 mount 预期 InvalidPageDigest、guest raw ReadyFailed/十一根闭包通过。 |
| 5.8 四新根及 PM/D90/D130/Audit | 下表五个独立签名 fixture 各完成 exact 十一根原 Termination/Completion/D130 与 ledger/lifecycle 双 ack、remaining owner/attachment=0、unique page disposition 完整、callback=false/WFI。first cause 保留；每轮 Audit drained 与 retained-terminal 序号互斥且精确覆盖所有 issued sequence。 |
| 5.8 outstanding I/O/停止业务 | host 双方真实 declareExit/Frozen 后才 terminal 的 Return/Revoke、错代、abort/retry、scrub/replay/唯一 release；Native Read/Flush 原 Pending→原 provider-death terminal→十一根回收。Read 的 SystemSecret WriteTransferred Buffer 在双方 Frozen 后返还，原 provider projection 关闭，最终 old generation 失效。两轮 first-exit 与 final next sequence 相同，无新普通 Invocation。Flush 已 execute Success 但未 ReplyCommit，调用者没有成功 receipt；raw 原 ReadyFailed 后停止。 |
| 5.9 联合出口/authority/debt | 同次回填当前 plan/tasks/phase/project/索引；历史记录保留。C4 phase exit 只表示本窗口闭合，长期 VERIFIED、C5/M1 与旧 POC 删除仍各有后续门。 |

按初审 §5.8 的原口径，每个 host 拒绝不需要再与全部 guest 故障作笛卡尔积。Audit 失败/满载/预留/无覆盖的 host 机制证据，与真实故障整代退出中完整 drained/retained conservation 共同闭环；没有新增“必须在满 Audit spool 时逐根重跑 guest”的门。stale/alias 的 host 无 mutation 断言与真实 Buffer generation 退休、双退出和资源闭包按各自层级对账。不得据此宣称真实硬件掉电或介质持久性。

## Root and I/O matrix

| 故障 | Native QEMU run | issued Audit / drained / retained |
|---|---|---|
| PM | `exit-pm-audited-qemu-01` | 518 / 517 / 1 |
| Package | `exit-8-fixed-qemu-01` | 516 / 516 / 0 |
| Identity | `exit-9-fixed-qemu-01` | 353 / 352 / 1 |
| Credential | `exit-10-fixed-qemu-01` | 376 / 375 / 1 |
| assembler | `exit-assembler-audited-qemu-01` | 564 / 564 / 0 |
| Block Read reply-loss | `block-read-reply-loss-qemu-09` | 9 / 7 / 2 |
| Block Flush reply-loss | `block-flush-reply-loss-qemu-03` | 343 / 341 / 2 |

五根故障的 `matrix.json` 每行绑定各自 source patch、双 profile、完整官方 gate、独立签名输入与原日志；故障 profile 有意不同于正常 profile，不拼成一次正常运行。PM started=2047/ready=1023 是实际注入点；只有 late assembler 行要求并观察 all-Ready=2047，原 PM Waiting/source-free SleepUntil 与 Kernel/Killed/status15 barrier 同轮记录。Native production code 由修复基链与最终加载段一致性衔接，正常最终链单独重跑。

Read/Flush fixture 只在独立 checkout 的 Block execute 成功后、原 ReplyCommit 前调用既有 ProcessExitDeclare。首故障是 Block role4 的 RootLost index3/status22，随后原 raw role6 ReadyFailed/status6 不覆盖 first cause。Read 旧 Buffer slot3/gen2→Vacant/nextGen3；Flush 没有 bulk。新版 observer 在投影 Rust enum 字段前检查活动 tag，并显式保留 preterminal/retired metadata，避免 GDB inactive-variant 假阳性。旧 Read01–08/Flush01–02 与各拒绝原因全部留存，不改 timeout=300。

四次原 mount 对 pristine/terminal Read 与 Flush inputs 均 RC0，store 均为 anchor19/Open/session1，无 RecoverOpen 或 preparation Head；新版终端磁盘与上一轮输入字节身份另列。Flush 对调用者的 completion unknown 与 fixture 已知设备 execute 是不同事实；本次证明原业务停止、未发布新 anchor，不是物理掉电实验或所有 Write cut 的 guest 证明。

## Evidence delivery and next boundary

[Git 日志归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c4-runtime-acceptance-evidence/evidence/20261003-post-repair.tar.gz)包含 1179 个成员，其中 1178 个证据成员有独立 SHA-256/长度清单；归档 SHA-256 为 `3fe33d5d0cfd6fa2d8f74e940c9f0c74478090532a709e102158cd0e4d07f7dc`。从实际 fresh unpack 的副本核对全部成员集合、长度和 SHA，通过。raw/ELF 仍在本地冻结工件目录，以 SHA 绑定，不放入 Git 日志归档；私钥在仓库外且不归档。所有已知失败/诊断轮与源码 diff 原样保存。两个本任务独占 Cargo cache 已删除，回收 4548708 KiB；保留冻结的签名盘、ELF、类型与原日志，不清理其他任务缓存或用户配置。

C5 durable Audit checkpoint/self-accounting 尚无已批准递归交付协议。[候选草案](../c5-durable-audit-delivery/design.md) 不成为 implementation authority。下一步先落定此门；首次用户登录、shell、普通 Native 装配与 `/app`/`/deps` namespace 仍未实现，D130 首个普通长作用域 ReadBorrowed consumer 的 owner 核验必须先闭合。不得用 C4 preparation 输入或旧 PID/UART 路径代替用户激活。
