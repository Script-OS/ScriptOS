# Process 原共享 arena 的可编码代际闭环

固定生产基线 `c771b323c8d3001c9129360c7339c5ec8925afa4`。本项完成 Process 撤销身份、共享槽复用与正式 publication 的机械一致性修复。

此前 source-only 审计固定于 `0f69dd3`；本项实施 parent 已推进至 `c771b323`。冻结的独立 review 读时早于最终全套构建及清理，后续实际门由 owner receipt 记录。M1 full suite 复用了同源 preflight-green binary（Cargo fresh=true），RV64 本项重建为 fresh=false。

## 原 owner 与真实身份域

Process revocation 用 Process ObjectRef 的 type/slot/generation 经 RawHandle 编码，有效上限为 `RawHandle::GENERATION_MASK`。caller ProcessHandle 的 RawHandle 属于 caller HandleTable；测试通过实际 table resolve 取得对象身份。保留原撤销编码，不截断或回绕。

原 ProcessSlot 增加一个共同回收 helper，供原 boot capacity abort 与 published/plain/unpublished 三条 typed completion 的最终写入消费。最后可编码代际进入 Retired；其它代际保持 exact next generation。原 release、completion/tombstone、pending ACK 和 permit 回收顺序保持。allocator 先跳过不可编码 Vacant，再沿原 ACK/predecessor 条件选择。ACK 保留 exact completion/exit/generation 与幂等重放，新 occupant 不受旧 ACK 影响。

FormalProcessPublication 的原 valid_pair 拒绝不可编码 Process，原 abort/finalize 投影使用相同上限。Thread 继续消费其独立 u32 代际域。没有新增持久字段、registry、marker 或另一份 completion。

## 实际执行及边界

四个新测试在 baseline2-red 与 final 使用完全相同的测试模块。baseline2 两个生产前缀 byte-identical 于固定 parent，其余666个输入相同。三个 lifecycle 红控制在下一次真实普通 self Stage 处返回 ResourceExhausted；formal 红控制接受不可编码 reserve。红 loop 在首次失败处停止，不据此声称每个内部支路都分别失败。

绿色 completion 控制执行 plain/published 两条尾部、mask-1/mask 两个边界，经原 ACK 后执行普通 Prepare→self Stage→非空 Commit，并检查 pending ACK、wrong exit/generation、exact ACK 与重放。另两项 lifecycle 控制覆盖不可编码 Vacant 跳过、最后合法代际的 boot capacity abort 后普通启动；formal 控制执行原 abort 与 finalize 两条投影。

completion 使用既有 focused AddressSpace closure fixture 和原 typed primitive。第三条 unpublished 尾部仅有共同 helper 源码检查与既有 rollback/full-suite 控制，没有新增独立边界执行，也没有实际物理 D90 teardown。正式 projection fixture 不代表实际 SYSTEM/User admission。

| 门 | 实际结果 |
|---|---|
| baseline2 四项功能控制 | RC101，0 passed / 4 failed |
| 修复后四项定向控制 | RC0，4 passed / 0 failed |
| M1 host lib suite | RC0，1231 passed / 0 failed / 原4 ignored |
| 默认 host lib suite | RC0，1089 passed / 0 failed / 原4 ignored |
| JSON RV64 formal-m1+c4 release lib | RC0，fresh=false，build-finished success |
| 独立 exact binary review | 红4次RC101；绿8次RC0，合计12执行/8 distinct测试 |

独立绿色复验包含四项新控制及四项原 ACK/退休/boot token/formal scheduler 回归。其19项 input/binary binding 检查是来源对账，不是产品测试。首次 baseline-red 配方因测试中 RawHandle 未限定路径而编译失败，无 binary；日志保留，不计作功能红。

## 保存与资源

[冻结执行归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/process-revocation-generation-integrity/evidence/20261007-process-generation-integrity.tar.xz)保存四组668-file source、actual argv/env/RC/stdout/stderr、host binary、实际 RV64 rlib/rmeta、修正后的 Luna 身份域 addendum、独立 review 的50个冻结文件及其 mode/size/hash manifest。归档 `logs/final-source-checks.json` 核对 parent/红绿生产与测试/最终源码/实际门；`logs/native-artifacts.json` 绑定 Cargo JSON 与保留产物。

RV64 rlib 23339282 bytes，SHA-256 `0d209bff3c5c32e34626c1a408ea1340b260336762efd2dc66e6b40a993463d1`。独立 review 报告6679 bytes，SHA-256 `0933a511a56048f87a89aafefe0d7844fd2f9b54c949f12bd6b2da5aeccea9ea`；其冻结 manifest SHA-256 `58e647e3d4902ce0d12a9814292f099deaecf64f6eafa650284391f88e1acdd3`。完整归档实际成员 bytes/hash/mode 与 hardlink 核对后，仅清理本 agent 专属 Cargo target。

执行归档39375172 bytes，SHA-256 `5bd0f79db62b2d0c6e2b3292f61da16196238c78c57e4ff9575737919a79adf9`，2771个 payload files/2023个 hardlinks 全部核对；manifest SHA-256 `cebbdaa3ca165b7f6760d9f26420df81d1d5e55d0eb6b1ebc93b6a113c1175ea`。已删除专属 target 的723个文件、796062928 logical bytes，证据与 target 无 inode 重合，清理后证据 bytes/hash 不变。commit、push 与 exact remote 回执在冻结归档之外保留，避免循环绑定。

B1/B3、SYSTEM9/NORMAL4 实际 provisioning、完整 Native ELF/stack/resource freeze、物理 D90、guest、登录/shell 与 /app-/deps 普通运行仍按原 M1 任务推进。LaunchAuthority/StartPermit 及 ACK 后重开 boot producer 的可达性候选继续独立审计。
