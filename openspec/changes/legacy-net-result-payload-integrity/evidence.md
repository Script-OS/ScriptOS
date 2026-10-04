# H 结果载荷修复证据

## 实现

`shared::Message`总长40字节，路由头8字节，`payload`实际32字节。原app把均值写到`payload[32..40]`，PM也从offset 32读取。现在`net_protocol`的同源codec只使用`[0..32]`：magic、round_ok、u64吞吐、u32帧数、u32样本数、u64均值。PM按固定1024字节帧长由帧数导出`rx_bytes`；保留原H byte-exact、样本数和吞吐断言。

## 验证

- `cargo test -p sos-services --lib --locked --offline`：28项通过。测试直接使用生产codec和`Message`，覆盖实际32字节payload、末字节、错误轮、空样本与真实零均值的区分、u64大值及错误magic。
- 在隔离工作树（已提交基线加本change三个源码文件）以独立target构建RV64 release的`net-test`、`service-pm`，随后完整构建kernel、全部service/app镜像、boot及host `fatimg`：均通过。隔离运行没有读取另一位agent尚未提交的`service_net.rs`/`net_state.rs`修改。
- 第一轮真实QEMU在H前的J阶段报告`IPC pool exhausted at process-create time`，未拿它作H证据。第二轮同一镜像启动，H virtio轮和simulated轮各完成8×1024字节byte-exact；两条`RESULT sent to pm (round_ok 0), err 0`抵达PM，PM分别记录8个echo样本及平均ticks，吞吐为40688与3319 bps，指标比较通过，出现`H OK`。host echo helper恰记录8帧；net pid 12退出协议批准；A/B双SRST收口并出现`F2 OK`。针对本次日志的H锚点计数断言通过：round complete 2、RESULT 2、PM两轮各1、metric assert 1、H OK 1、helper frame 8、net exit 1、F2 OK 1。
- 完整`run.sh`最终仍返回1：D1 checker要求`[sos-kernel] IPC queue of P2 grew:`，本次日志有`D1 OK`但无该增长行。H位于D1之后且已实际收口，故不把该runner退出码记作H失败或全链通过。独立B NORMAL的virtio-blk/FAT读盘故障另由review agent排查；本次VERIFY的B是quiet boot并完成双SRST，不能代签B NORMAL。
- `openspec validate legacy-net-result-payload-integrity --strict --no-interactive`、`git diff --check`和源码格式检查通过。专用target与隔离工作树在验证后清理。

本项只证明旧H结果边界、同源codec和上述retained guest场景；不代签formal Native网络接线、普通登录/shell/app-deps或其它独立缺陷。
