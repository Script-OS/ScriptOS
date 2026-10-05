## 1. 原实现审计

- [x] 1.1 核既有扫描/分类修复、原12类与baseline、P0-C及formal verifier调用边；冻结同源输入，以真实rg和wc错误对照确认计数阶段误报，归档8次原始argv/RC/输出。

## 2. 最小修复与复验

- [x] 2.1 在原checker保证计数操作成功且结果为完整合法非负整数后才进入比较；失败以类别/阶段诊断非零拒绝，不签收失败类别或打印整体成功/归零；保持POSIX sh，不改pattern/scope/分类/baseline/profile/runtime。
- [x] 2.2 按最终计数实现做外部宿主正反对照：有匹配、无匹配、空输出错误、有输出错误、无效结果；核default/expect-zero/details及原rg/分类错误，运行真实default/details保留实际超限拒绝，完整记录argv/RC/输出与输入哈希。
- [x] 2.3 核限定diff、OpenSpec strict与证据归档，由Root独立复核后回填本项；不代签formal profile、双VM签名source、C5/C6/C7或登录/shell/app-deps任务，不新增Cargo残留。修复后收据见[独立复验](evidence/final-count-result/README.md)。
