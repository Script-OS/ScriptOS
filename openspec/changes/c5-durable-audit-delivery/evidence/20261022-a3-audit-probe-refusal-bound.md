# A3 Audit Raw 就绪探测的跨调用拒绝界

## 改动与边界

SYSTEM Audit 在 collecting Ready 后、申请 MM owner window 前，继续用无 Buffer 的 RawStore `ProbeReady=11` 检查 provider 挂载与 Published/Ready。只有原 `StartRefused(OperationDenied | WrongState)` 是无 Invocation、无 provider 效果的可重试结果。现在同一次 Audit 启动最多接受 2048 次此类拒绝；达到上限后沿原 `fail_after_ready(7)` 声明退出。成功后的 MM window、Head 恢复、批次 ObjectPut/Ref CAS、Seal/Ack 与 NORMAL Audit 路径均未改。单次 Raw 调用的原绝对 deadline、四次 `WouldBlock` Start 界与 2048 次存储工作界不变。

本项仅给跨逻辑 `ProbeReady` 拒绝一个有限工作界，不代表 Raw 可用性或磁盘空间预留。2048 是本启动可接受的拒绝次数上限，不从固定 2048 条 Audit spool 推出时长保证；本项未做强制拒绝达到上限的 Guest 注入。正常启动的真实路径由下述完整签名构建与 Guest 证明。

## 验证

使用用户授权的既有 Ed25519 测试密钥，原 `build-m1-machine.py` 以 generation 53 完成完整 SYSTEM9、NORMAL4、双 kernel、签名 source 与 HiveBase 构建。`completed.json` SHA-256 为 `e377540a4f15aa410936c4dbd2be11b60877a09afec65ae16278b2240f279698`，28 个 producer 调用，`source_inputs_unchanged=true`；原 Native Stack/SP proof 收据 SHA-256 为 `2e6eba21082d721efb538fd4032d9cf23c689cdda342bf4406025168ad336c92`，RC0。

Audit 源变化先由原 Native sort fingerprint 门拒绝；逐项核对 `select_prefix`、2048 条入口守卫、record 类型、Rust sort 闭包均未变后更新该源码指纹。`test-formal-native-sort-bounds.py` 12 项通过，保留未知闭包/容量漂移拒绝。服务宿主库 520 passed、1 ignored；最终 RV64 Audit 与整机资源门由 generation 53 构建验收。

同一 generation 53 的严格 SYSTEM9 Guest `PASS`，21 条事件包含九根规范 Ready 请求/成功回复、后续 restore 与 finish；最终收据 SHA-256 为 `8cd557ec58768b1e2c36039018d84f38da4b623f21688c2089330121091c74c2`，实际 484.3 秒，无超时。进一步启用原 Native Namespace 与 durable Completion consumer 观察，严格 Guest `PASS`，1519 条事件，939.8 秒，无超时；收据 SHA-256 为 `28dcb9985fc32b4d4ea7a644c8d5ccf950d189cd1e002e97304a50c7c33393e0`。两次均用原独立构建产物和未修改的正式观察器，完整收据及停止盘保留于 `/private/tmp/scriptos-m1-a3-probe-bound-generation53-20261022-{system9-long,completion}`。

调试过程中，generation 52 的每轮额外 Clock 查询方案未保留；其严格 SYSTEM9 仅给 300 秒，收据 `FAIL`/timeout，不能据此判定产品回归。最终计数方案 generation 53 的第一次 300 秒门同样在第八根后超时；放宽到与既有约 1001 秒 Completion PASS 相符的窗口后，上述 SYSTEM9 与 Completion 均通过。两份短窗口失败收据分别保留于 `/private/tmp/scriptos-m1-a3-probe-bound-generation52-20261022-system9` 和 `/private/tmp/scriptos-m1-a3-probe-bound-generation53-20261022-system9`。

## 仍开放

持续同盘重启的近满盘 Audit `CommitObjectPut` `ResourceExhausted`、普通高低水位、维护/终止预留、全局工作预约及 full-disk pause/stop 仍沿 A3 2.3r/2.3d 开放。此片没有重复多轮同盘恢复，也没有将有限首启与 Completion PASS 扩展为 M1 完成。
