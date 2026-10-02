## 1. 历史成功闭包

- [ ] 1.1 核原 journal/record/publication 接口与 Native Entry，确定成功历史、pending Prepare、NotPublished 和 current-trust 的独立裁决；复现 catalog 外 Published/Existing 的当前遗漏。
- [ ] 1.2 沿既有有界 history/raw reader 补齐成功记录的 exact candidate binding、actual winner record、claim 与完整对象/证明闭包检查，不限 catalog 集合，不新增平行 verifier/registry。
- [ ] 1.3 将全部必要检查接到 Ready 前，任一失败 invalidate 并走原 ReadyFailed/D90；预算耗尽不得截断或跳过。

## 2. 回归与真实输入

- [ ] 2.1 添加组合负例：B 完整 catalog + A 非 catalog 的 Published/Existing，A 的 root/claim/index/fragment 缺失或损坏、长度/revision 错误必须失败；保留 exact request/terminal 断言。
- [ ] 2.2 添加完整历史、不同 candidate Existing、pending/NotPublished、空 journal offline catalog 正例；证明 trust 撤销不回滚完整历史，当前准入仍拒绝。
- [ ] 2.3 用原 raw ObjectPut/claims/RefCAS 构造实际持久 A/B corpus并恢复，覆盖失败重载、预算耗尽和 reply/custody failure，不用 RAM publication 表代替事实。

## 3. 联合门与交接

- [ ] 3.1 核新启动 I/O、MM heap、Audit spool 和 actual ELF 完整调用图/余量，运行相关 host/cross/debt/签名 raw 回读门。
- [ ] 3.2 将修复后的 exact 输入交 C4 外部验收矩阵复验；依据结果回填原 task 5.3 与当前状态，不提前宣布 C4 exit 或 C5 授权。
