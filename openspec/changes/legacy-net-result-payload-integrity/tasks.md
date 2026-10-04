## 1. 原 H 结果最小闭环

- [x] 1.1 核对Message实际32-byte payload、net_protocol结果定义、app七字段编码、PM读取及原RTT修复证据；保全当前panic与peer guest日志，区分独立执行和转引。
- [x] 1.2 在现有net_protocol收敛32-byte结果合同，同步原app/PM及说明；去掉当前固定帧长的重复字段，保留样本可用性与u64宽度，不扩大Message或增加结果通道/兼容decoder。
- [x] 1.3 同源codec回归覆盖正常/失败轮、空样本/真实零、u64大值及边界；构建受影响RV64消费者，实际H两轮验证RESULT与退出，独立记录B读盘及完整VERIFY限制。
- [x] 1.4 完成OpenSpec strict、证据回填和专属产物清理；不混HPA/DMA修复，不把retained POC、host或cross代签普通登录/shell/app-deps。
