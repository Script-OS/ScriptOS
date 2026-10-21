# BP2 last-usable 首启与重启边界

本轮在原 assembler owner 中把初始 Selection 的 `last-usable` 提交约束到同一已选 Assembly、所需目标及其传递 `Requires` 前置的真实 `Started`/`Ready` 事实；同一 Selection journal 的 Prepare、保留 Ref 与 terminal CAS 仍由原 RawStore 路径执行。`native-content` 是一次性应用，机器图不再把它列为持续 `required_target`。签名构建使用仓库外测试密钥。

generation 45 生产构建位于 `/private/tmp/scriptos-m1-last-usable-generation45-20261021-output`，`completed.json` SHA-256 为 `faf56cd95986cad7df2e0e8c25164563c54eafd454f33da275992723f8e07a99`；原 Native Stack/SP proof 通过。正式 fresh Guest 位于 `/private/tmp/scriptos-m1-last-usable-generation45-20261021-guest`，严格 `--native-namespace-mainline --ordinary-completion-consume` 收据为 `PASS`：1523 条公开事件、`inputs_stable=true`、`timed_out=false`、GDB/QEMU 均退出 0，`receipt.json` SHA-256 为 `2b37f9159bb8d19929f239c9893c2904021da2c2c9e0616cdca45445aa3f956e`。原盘 normal RawStore 的独立 mount/Ref 查询读得 journal Head 序号 313、初始 Selection 保留 Ref 序号 39、configuration 保留 Ref 序号 40、`last-usable=next-start` 的更新 Selection 保留 Ref 序号 307；更新对象 ID 为 `4f97332f4ba726eee12a7465f971b2254958586f973d1de61e4a619c1843dbc3`。这证明更新对象及保留事实实际落盘，正式 Guest 的现有 reducer 尚未将该 Ref 的完整 journal 回读纳入 PASS 谓词。

从该 PASS 盘复制重启的诊断不构成恢复 PASS。角色 1–8 Ready 后，角色 3 的持久 Audit 以 `WrongState`、阶段 9 退出，第九个 assembler Ready 未发生。诊断盘的 Audit Head 从首启序号 361 增至 555，normal RawStore 的当前 Ref tree root 已到 31 MiB 区尾附近；最后一个 99 条 Audit 批次有 87 条 RawStore、9 条 MM、3 条 Entropy 来源。该路径在 Audit 持续维护写入时耗尽当前原盘空间，先于 assembler 的 Selection 恢复结果。需沿 A3 的持续压力/维护额度和明确的恢复盘预算另验，不把此失败误判成 BP2 恢复通过或 Selection 错误。

后续 128 MiB M1 镜像的独立有限对照已让同盘第二次启动完成九个 Ready、普通 Namespace 与 completion 消费；冻结 verifier 的父/子严格收据均为 PASS，子停止盘再次读回 last-usable Selection retention Ref，Completion Head 的 previous pair 精确指向父 Head；见 [A3 容量证据](../../c5-durable-audit-delivery/evidence/20261021-a3-m1-normal-capacity-restart.md)。这不改写上述 31 MiB 原盘失败，也不证明第三次启动、持续净容量、BP2 管理 grant 或完整 M1。

本轮 host `scriptos-system-services` 双特性 520 passed、1 ignored，formal sort 12 项、M1 verifier 71 项及 OpenSpec strict 均通过。BP2 的 RO view、管理 grant、完整同盘恢复与 BP3 故障矩阵仍开放。
