# F1 Package 内容读取实施检查点（2026-10-08）

## 本次交付边界

沿原 Package owner、machine CatalogBinding、publication Ref、独立 current trust 与完整 Native checker，实现 revision 2 的 Record/Content/Provenance range；原 provider/client、machine invocation/bulk、kernel 与 local-peer shapes 同源更新。单次 range 上限 8192 bytes，内容及 proof 的 aggregate/work floor 和实际 Raw 调用计数由独立 machine policy 限制。外层 absolute end/epoch 约束所有业务 Raw 读取；取消 grace 只 reap 原 Invocation。完整验证及末次 Ref 对账后才 late Describe/copy caller Buffer，之前的 staging 保持私有。

Assembler 沿原 domain-4 恢复和 source 读取路径，用原 Package 两页窗口独立核 catalog、winner record、全部 content/proof 的完整 hash；同一检查共享 absolute end 和有限实际调用计数。该输入完整性检查不产生独立 composition/Assembly/LaunchAuthority、普通 MM Prepared、Start 或 NORMAL。

本检查点保留完整 task 2.1.2 为 OPEN。Package GlobalAlloc 的未知/失败内存路径仍 fail-stop，MM backing deadline 尚未被 query outer end 约束；独立 `package-query-memory-lifecycle` 五项继续开放。持久审计 A2/A3 是本次真实启动验收发现的另一前置，单独实施。

## 实际验证

保留目录为外部 `package-content-20261008-v2`。以下均来自实际命令、receipt 和产物读回；旧失败代际与当前代际分开保留。

| 门 | 实际结果 | 证明范围 |
|---|---|---|
| host-v21：system-services | 291 passed | provider/client、query 和原服务接点 |
| host-v21：shared | 606 passed | wire、policy、启动批准与完整性合同 |
| host-v21：sos-kernel | 1228 passed / 4 ignored | grant/shape、production resident 准入和回滚 |
| host-v21：packaging | 419 passed / 25 ignored | typed machine 和原 producer 合同 |
| host 合计 | 2544 passed / 0 failed / 29 ignored | 66 suites，64 个实际 ARM64 Mach-O 测试 binary 均保留；Cargo artifact 与实际执行路径双重绑定 |
| producer-v5 | 原 20 次实际命令均 RC=0 | 17 个编译产物、38 个 post-ELF inputs 与 628 个源码输入完整绑定并读回 |
| HS 原静态栈门 v5 | RC=0，123552 < 131072 bytes | 原 verifier 的静态门；独立 ELF reader 为 735 functions / 722 stack metadata，不能冒称全 VU 累计栈或动态压力证明 |
| strict first-v5 | RC=124，900.329181375 s，inputs stable | 8 个 canonical Ready 成功，共 17 events；无 Assembler Ready/额外 restore/finish |
| restart-v5 | 未运行 | 首次失败，不制作同盘重启回执 |
| post-Package diagnostic-v10 | RC=124，600.464608375 s，inputs stable | 69094 events，公开请求/同 frame exact sepc+4 回复及原 ELF named entry；诊断不替代严格 Ready 门 |

当前 producer 的 source 为 7020736 bytes，SHA-256 `ae750cdaafbd16d233b36c54f6ff8226175523befdac03bd6683f7fc9fc8799d`；raw 为 100663296 bytes，SHA-256 `041437b7cbf56952dea4f40df4822873d442f04b1c185d98d6fdac52ed1794f3`。628 个实际 source inputs 在 host-v21、producer-v5 和 guest 前后逐字一致。41 个变更的手写 Rust 文件格式门通过；两个相关 OpenSpec strict 门通过。生成的历史 checked profile 由原 typed emitter 两次实际生成并比较，仅更新重复 memory 投影，历史 roots/ELF/digests 保留。

单独 HS Cargo host-v20 实际 RC=101：原 `sbi-rt 0.0.3` 的 RV64 寄存器内联汇编在 ARM64 host 上产生 43 个错误，未执行测试 binary。该失败保留，不计入以上四组 host PASS，也不为此修改依赖或架构。

## 启动内存边界

原 Package 2 MiB arena 的完整 512 页现在进入原启动 virtual/preserve/resident 准入。原 shared C4 resident arena 从 8 MiB 调为 10 MiB，同一 owner 派生 2560 个 semantic/physical/import/gateway slots；SYSTEM 批准 preserve/resident 为 2560 页，virtual 4096/per-root 1024、VM leaf 4096、DMA pin、frame ledger、stack/table ceilings 保持独立约束。

旧容量诊断绑定旧代的 1909 个启动页：Preserve `base=136,count=8` 在 page139 找不到第2049个 Vacant slot，原 ELF 分支和 canonical Aborted14/局部回滚相符。新 producer 的启动 image 数为 SYSTEM 1947/1629/1929（virtual/preserve/resident）；计入 Package512、Assembler40 allowance 后为2499/2181/2481，resident 剩79页。NORMAL静态数为738/650/730，但未运行 NORMAL guest。这些是必要静态准入与旧失败因果，不是任意最大输入、全图或持续运行的实测准入。

## 本次真实阻碍：AuditCapacity

diagnostic-v8/v9 捕获 Package Ready 原 frame 的规范退出声明 `[2,15,9,0,0,0,0,2]`，仅此不能确定先前失败请求。v9 还记录 Assembler39、Package237个 scause15 写页 fault；不能把所有记录直接称为已恢复的正常 fault，也不能根据尾部 Block read 推断死锁。

v10 的完整公开 Native 请求/回复补齐了错误链（本次 end `101600555120`、epoch1，与其他 run 的数值分开）：

1. Package 原 frame `1537986152` 向初始 Raw endpoint slot3 `281474993487875` 发起 `ReadObjectRange` Start，descriptor 为 `1688862308958216`。
2. 原 ELF `return_formal_ordinary_terminal_reply` 入口后，同一 frame 的原 sepc `2398872582` 精确增加4，实际回复 `[20,0,0,0]`，即 AuditUnavailable。此前本次实际回复没有15/20。
3. 同一 descriptor Buffer 的 META_CLOSE 回复 `[15,0,0,0]`；随后 Heap 的 ClockNow 回复 `[15,0,0,0]`。
4. Package 发出 Heap stage9、status15 ProcessExiting 的 ProcessExitDeclare 请求；没有观察退出回复、teardown 或 D90 完成。

源码绑定排除：该 named reply 的调用族只有审计容量失败、Invocation Close 和 terminal-only guard。前者在 admission/revalidation 成功后提交 AuditCapacity 为 BootGeneration Unhealthy，再固定返回20；Invocation Close 要求 Invocation type/META_CLOSE，与本次 Endpoint业务op2不同；terminal-only guard固定返回15。因此本次公开 Endpoint请求/named入口/实际20与绑定源码、delivered ELF 共同定位原审计容量失败的成功提交分支，不猜私有 ledger 布局。

原 Audit root 只 Drain 到2048条易失 spool。Drain 标记 Delivered，只有原 seal/exact ack 才前移 acknowledged cut 并归还 admission window；当前 consumer 未调用它们。不能先 ack 易失记录、覆盖 spool 或提高常数替代持久提交。下一工作沿现有 `c5-durable-audit-delivery` A2/A3 的 Audit 自域 batch/Head durable、exact ack、维护净额度及压力闭环展开，完成后再重跑 F1 严格首次/同盘重启。独立 reviewer 同意该 source unique join 与范围边界。

## 保全与磁盘

实际执行的64个 host binary、17个当前 native/host producer artifact、628份 source、原 raw/firmware 身份、全部命令/回执、失败代际和独立 reader/报告保留。私钥保持在 checkout、证据和 Cargo target 外；原公开测试公钥逐字匹配，没有改机器 trust roster，缺失的旧临时原始回执不重造。

本次独占 host-v3、native-v2/v4/v5 Cargo target 在制品保留、SHA/字节读回后清理；每次清理有前后 receipt。其他人的 target、reviewer leaves、固件和9个已有修改文件均不清理、不纳入本次提交。完整证据由 [归档索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261008-f1-package-content-input-archive.json) 与有界分片保留，归档逐项名称、字节数和 SHA-256 读回一致；原外部路径也保留。重复证据仅在字节哈希一致后原子替换为硬链接，不改变任何原路径或内容。完整 F1/F2/BP1–3/B3/B4、ordinary MM/login/shell/apps/deps 和 M1 继续开放。
