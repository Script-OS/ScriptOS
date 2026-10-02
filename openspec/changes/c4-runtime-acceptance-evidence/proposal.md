## Why

C4 出口的最终 `ELEVEN_READY` 证据存在 P1 判定缺口。保存的 `final-raw-59/census59.gdb` 在 kernel `+0xe4b14` 计数，达到 11 立即 `quit`。当前 ELF 的 `llvm-nm` 证明该地址是 `formal_handle_boot_root_ready` 入口；ordinary 根的 digest/ledger/wake 预检和 Ready 提交均发生在其后。因此最后一次请求即使被拒，该 census 仍能打印成功，且日志没有 exact root 身份与提交结果。该结论证明验收观察不足，不证明 assembler 实际提交失败。

此外，正式 `verify-formal-c3-qemu.sh` 仅验 source/private owner 安装便退出；C4 双启动与故障实验依赖本地临时 GDB 脚本和日志。tasks 5.8 要求四新 root 死亡和 PM 丢失的实际闭包，§441 所列三次 guest 实验没有逐项提供该矩阵的最终输入证据。需逐项审计覆盖，不能把历史根失败或通用 host 测试计数直接当作每项运行证明。

继续逐项核对还确认 E1/P2：§442 以 `begin_object_put_over_capacity_fails_closed_without_truncation` 宣称关闭 raw 容量负例，但该测试只拒绝单对象尺寸超过协议上限，注释明确不检查 store 已用容量。它不能关闭 §440 自认的持久容量耗尽缺口。5.7 的首次 runtime RecoverOpen 与无用户状态在原记录中仍是推断，Run A/B 的原始观测材料也未在当前保存目录找到。逐项结果见 [task-spec-audit.md](task-spec-audit.md)。

## What Changes

- 将 C4 成功判定改为提交后 exact generation/root 集合全等，核验每根 Ready 结果；拒绝入口次数、重复请求或最后一根未提交造成的假阳性。
- 把现有外部观察流程整理为可复现的验收入口，动态从当前 ELF 导出地址，保留每轮输入与结果。
- 对同一最终签名链完成双启动、CryptoReady、持久准备以及任务要求的故障矩阵；逐项记录直接运行证据、host 证据和仍未满足项。
- 按复核结论校正 tasks 5.2–5.9 的证据等级，分别记录单对象尺寸、history/MM/staging 上限与实际 raw 已用容量不足，而不是先承诺 C4 出口。

本 change 仅立项，不执行 harness 或 runtime 修改。

## Capabilities

无系统需求变更，`skip_specs: true`。沿原 C4 设计、D125/D128/D130/D131 与测试纪律验证既有不变量，不创建第二份 capability spec。

## Impact

主要涉及 `crates/boot/` 外部 harness 与 OpenSpec 验收记录。优先消费现有 ledger/receipt/保存帧，保持 production 逻辑不变；若现有事实无法观察，先提出具体观测设计再实施。依赖 [门禁交付修复](../c4-formal-gate-clean-checkout/proposal.md) 和独立 [Package 历史闭包修复](../c4-package-history-closure/proposal.md)，结果交给 [状态同步](../c4-phase-state-reconciliation/proposal.md)。审查证据见 [review.md](review.md) 与逐项矩阵。
