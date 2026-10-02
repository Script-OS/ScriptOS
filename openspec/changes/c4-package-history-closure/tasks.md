## 1. 历史成功闭包

- [x] 1.1 核原 journal/record/publication 接口与 Native Entry，确定成功历史、pending Prepare、NotPublished 和 current-trust 的独立裁决；复现 catalog 外 Published/Existing 的当前遗漏（源码审计与隔离组合 proof 见 review.md、evidence.md）。
- [x] 1.2 沿既有有界 history/raw reader 补齐成功记录的 exact candidate binding、actual winner record、claim 与完整对象/证明闭包检查，不限 catalog 集合，不新增平行 verifier/registry（见 `verify_history_records_with` 及定向回归）。
- [x] 1.3 将全部必要检查接到 Ready 前，任一失败 invalidate 并进入原 ReadyFailed/D90 源码路径；host tests 覆盖失败时 revoke 与预算终态，不把静态接线冒称 Native guest/runtime 观察。

## 2. 回归与真实输入

- [x] 2.1 已覆盖非 catalog Published/Existing 的缺 index/fragment、缺 claim、candidate/root读取失败、长度/revision/hash 错误；已覆盖 B 完整 catalog 不掩盖 A 缺 claim。各拒绝保持 exact Fake request/terminal 断言。限制：坏输入维度与 B+A 组合尚非全交叉矩阵，见 evidence.md。
- [x] 2.2 已覆盖完整历史、不同 candidate Existing、pending/NotPublished、空 journal offline catalog，以及历史 key/epoch 撤销不破坏完整历史而当前 catalog admission 仍拒绝（见 evidence.md）。
- [x] 2.3 已用原 raw-store ObjectPut/claim/RefCAS helper 建立持久 A/B COW image 并从 remount 读取；覆盖 A 缺 claim、失败观察撤销、timeout/custody 与 Fake provider ResourceExhausted。该 budget/容量终态是脚本化 provider Fake，不是 raw committed physical-capacity exhaustion；不宣称实际盘满。完整范围见 evidence.md。

## 3. 联合门与交接

- [x] 3.1 核新启动 I/O、MM heap、Audit spool 和 actual ELF 完整调用图/余量，运行相关 host/cross/debt/签名 raw 回读门（official attempt4 RC=0；具体预算、root stack 与证据边界见 evidence.md）。
- [x] 3.2 将修复后的 exact 输入交 C4 外部验收矩阵复验；依据结果回填原 task 5.3 与当前状态，不提前宣布 C4 exit 或 C5 授权。

完成判定（2026-10-03）：见 [C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。本 change 的窗口完成不授予长期 VERIFIED 或 C5 apply。
