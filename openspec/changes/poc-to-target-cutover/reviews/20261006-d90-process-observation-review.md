# D90 Process 观察句柄审计（2026-10-06）

固定输入：`d99e55c13daf916e0ce52a4a7bff77aa9c297351`。`lifecycle.rs`、`capability.rs` 与上一轮固定 `0dff401fa68cc0e6ddda9673c0fa545320ebfbbf` 字节相同。当前 ABI 12/ProcessSelf、golden/catalog 及其他 agent 工作树修改均不作为本轮输入。本轮只核对原 D90/LIFE-1 的观察槽关闭，不是整个 OS 或普通 guest 的完成审定。

## 原 task/spec 逐项核对

以下源码行号均指固定 d99。原合同是 [Startup/exit](../../../../docs/architecture/execution/startup-and-exit.md)与 [Native ABI v9.1](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)；StartPermit 前项完成情况见[终态观察项目](../../start-permit-terminal-observation-lifetime/tasks.md)。

| 核对项 | 固定实现与判断 |
| --- | --- |
| StartPrepare 私有 ProcessHandle | `lifecycle.rs:13655–13660,13920–13923` 实际安装 caller-local Process/permit；`25020–25030` 使用零 rights/deadline/budget/depth。Startup `602–606` 与 Native `925–939` 允许该私有观察，但禁止 pre-Live 发布。合法 producer，无须伪造 Process identity。 |
| Process lifetime owner | `lifecycle.rs:19237–19247` 实际 final-close 对所有 Process 跳过 external release，lifetime 属于 lifecycle slot；`objects.rs:487–493` 通用 production release 对 Process 为 no-op。观察槽不拥有 target 生命周期。 |
| exact HandleTable 全量计划 | `capability.rs:496–536,541–615` 枚举可关闭观察、固定 snapshot/slot/capability，重验后 vacate；没有忽略 foreign Process 的合同。Startup `918–927` 要求 full preflight、actual close count 和 quiescent post snapshot。 |
| published final-handle 接受门 | `lifecycle.rs:19577–19662` 只接受 object 等于 owner 的 Process，foreign Process 落入 `UnsupportedOperation`。与合法 producer、全表关闭和 commit 所有权不一致；P2 已复现。 |
| generic Close 控制 | `capability.rs:880–903,3364–3373` Process 不属于 requires-typed-terminal，通用 Close 删除本地观察；probe 使用 production ObjectAuthority 完成相同观察槽的显式 Close，target 保持 StartFailed。不能把调用方先 Close 作为 D90 正确性的前提。 |
| StartPermit 与 child abort | Native `1372–1378` 要求 freeze 前闭包 Prepared permits，原 host fixture `lifecycle.rs:29414–29568` 核对失败不变/abort/restored handles。本 probe 先经真实 permit Close，使 child StartFailed，仅留下 Process observer；不把已修的 permit 问题重复立项。 |
| D90/D130 与 completion | probe 依据原 `retained_permit_typed_completion_case` 的流程，调用既有 fixture helper 重新执行 fault views、Wait freeze、D130 和六页 scrub，再调用真实 published final-release prepare；未直接调用该测试函数。foreign observer 导致拒绝，父保持 Reclaiming、无 completion；Close 后的 self-only 控制完成 PublishedD90、actual closed count=1。 |
| production aggregate 边界 | `production_runtime.rs:4376–4440,5743–5759,5798–5815` 仍与 BootGeneration root closure 组合；普通 assembler/PM runtime consumer 不在本观察中。不能由私有 host gate 推导真实 PM guest 已卡住。 |
| 当前 ProcessSelf/F1 状态 | Native ProcessSelf 新 operation/ABI 12 为实施侧独立切片，工作树不作固定验收；原 C5 F1 exact target/Assembly/mint/MM Prepared/consumer 仍开放。本 probe 手工 self observation 只作 host 正向控制。 |
| 后续启动体验 | 本项不验收登录、shell、普通应用和 `/app`、`/deps`。先修原共享关闭门，完整用户链按原 C5/BP1/F2/B1 task 继续。 |

## 确认发现：foreign Process observation 阻止 published final release（P2）

可复现条件：一个已 Live 的普通 assembler 机制 fixture 通过真实 StartPrepare 取得另一个 Process 的私有观察句柄，随后真实 Close 该 child StartPermit 使 child StartFailed，仍保留合法 Process observer。调用方自己的 fault/Wait/D90 freeze、D130 和六页 scrub 均完成；最终 prepare 在其 table plan 中遇到该 foreign Process 返回 UnsupportedOperation。表快照、两者 lifecycle、completion 和 external retain/release 均保持失败前状态，但无法提交最终 completion。

同一 fixture 显式 generic Close 该 foreign observer，再插入零权利的 self observer作为控制，实际 prepare/commit 能完成 exact PublishedD90，表为 quiescent、actual closed count=1，child 状态与外部引用计数不变。这定位到 final-handle 接受门，而非 D130/residency、StartPermit 或 ABI revision。修复方向见独立 [OpenSpec](../../process-observation-final-close-integrity/proposal.md)，四项 task 均开放；Root 未修改产品实现。

## 独立观察与证据边界

Root 从固定 Git 导出 `Cargo.toml`/lock、crates、machines、targets 共 **644** 个 build inputs，验证 length/SHA-256/mode，仅在 `cfg(test)` 内新增一个审计函数；产品函数不变，source manifest 与 overlay diff 分别保全。首轮编译和观察成功，无失败尝试。

```text
cargo test -p sos-kernel --lib --locked --offline \
  lifecycle::tests::audit_foreign_process_observer_blocks_published_d90 \
  -- --exact --nocapture
RC=0; 1 passed; 0 failed; 0 ignored; 1037 filtered out
```

观察的绿色结果证明修复前的不期望行为，不是修复验收。NoopPublication/FakeObjects、fixture authority/layout 和 host-issued `ScrubbedResidentReceipt` 只验证真实 lifecycle/fault/residency/table 机制组合；没有实际 VU、PM runtime、QEMU、Native ProcessSelf、HiveBase scrub 或完整用户启动证据。独立 Luna 只读源码 QA 通过六项检查，没有另跑 Cargo。

收据、固定源码、overlay、完整 stdout/stderr、工具版本、QA 与专属清理记录见[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/d90-process-observation-20261006.tar.gz)和[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/d90-process-observation-20261006-manifest.json)。只清理本次 Root 专属 `/tmp/scriptos-root-d90-process-observer-audit-20261006-d99e55c13daf`；不清理共享 target、其他 agent 缓存或签名钥匙，不调整原预算与债务基线。

## 实施回填：原 Process observation 门修复（2026-10-06）

以上固定 d99 的 P2 观察及证据保持为修复前结论，不把其绿色测试计为修复通过。实施侧沿[原独立 change](../../process-observation-final-close-integrity/tasks.md)移除 Process 与 holder 相等的 preflight 条件；其余产品函数和 Process 不走 external release 的 commit 保持。实际 child StartPrepare/permit Close、Live Commit、self/foreign 混合和空表沿完整 D130/published D90 正常完成。target Completed/复用后，两例另建实际 resident-backed holder，经完整 prepare/validate/commit 生成 count=1 的 closure/completion，并核对 snapshot、quiescent、回放、旧 completion/new generation Prepared 和引用不变。整张实际 creator table 移入唯一 holder table 是 NoopPublication host fixture 的所有权赋值，不是 production Move 或普通 PM/guest 接线。

unsupported mixed File、prepared snapshot、收窄实际 self grant 的 capability drift 和局部 generation 失配负例保留零修改拒绝；StartPermit terminal/child abort、BootRoot composite 和完整 kernel 回归保留。默认/C4 最终 1048/1146 passed；原正式脚本的中止 RC130、首次 profile 比较 RC1 和单独 profile producer 同步均保全，同源最后原门越过profile/cross/ELF/调用图/栈/格式后由既有三项债务PID808/800、固定大页237/236、裸地址624/610拒绝；14组3690通过执行/10 ignored。15实际ELF和专属清理结果见[实施收据](../../process-observation-final-close-integrity/evidence/20261006-process-observation.md)。本段是实施回填，固定提交的独立 Root 验收另记录。NoopPublication/FakeObjects、scope/layout、host scrub receipt、C5/C7/普通 consumer 与 guest 的边界不改变。
