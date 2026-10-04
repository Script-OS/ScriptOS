## 1. 原子进程生命周期

- [x] 1.1 重新核对两个 wrapper 与 run.sh 的创建、stdin、signal、wait/reap 路径，确认每个 child 的唯一 owner 及当前全局选择器缺陷。
- [x] 1.2 删除按名称终止进程的行为；在原创建者接缝保存本轮有效 child 身份，完成成功/失败/timeout/信号/部分启动清理，保持 stdin 和原断言。
- [x] 1.3 用宿主可控 child 验证全部退出路径、watchdog 回收与重试；无关 child 存活，本轮 child 无残留，不依赖全局 pkill/pgrep 清场。

## 2. 原路径复验与交付

- [ ] 2.1 单轮运行原 NORMAL QEMU consumer，保存完整 argv、输入、RC 和断言结果；仅按其实际历史范围验收，不代签 M1 power 或 branch tuple。
- [x] 2.2 更新本项证据并执行 OpenSpec strict；核对没有混入端口/日志重构、产品架构、C6/C7 切换或其他任务修改。
