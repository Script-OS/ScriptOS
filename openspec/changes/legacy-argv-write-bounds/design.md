# 在原格式内统一扫描与最终写入上限

## Context

PM 先扫描共享源区计算 argc，再把字符串和绝对 u32 VA 指针写入 app 映射的 argv 区。当前扫描允许内层循环因 `cur == len` 结束；写入则无论源区有没有 NUL 都写一个终止字节。容量预检没有反映这一差异。

合法 encoder 已输出 NUL 分隔且末尾终止的 bytes。无需为坏源设计自动补终止符的兼容规则；直接拒绝不完整源即可让源长度成为最终字符串区长度的保守上界。

## Decision

在原扫描内逐个确认字符串于源区内终止，并用 checked arithmetic 校验头、指针和最终字符串区的总量。保留当前空输入及防御性跳过空段语义，不能在这一容量修复中重新定义 argc/空参数或引入 quoting。

原 writer 的前提必须与扫描结果一致，逐个核对所有实际调用。若为测试共享纯计算，需要复用原算法、保持一个生产 owner，不复制第二份校验器；不把本轮提取的观察代码直接当成生产实现。

拒绝发生在该调用原有的 allocation/launch effect 之前；原消费者沿各自错误路径返回，不把失败 argv 交给 assembler、process_create 或 GO。boot shell 的 argc=0 初始化继续使用其原证明。共享源的现有时序需在调用点核实，不混入另一个共享内存架构改造。

## Validation

覆盖1016字节未终止拒绝、同长正确终止通过、合法总量1024/超限、空输入、argc16/17、源 offset+len 越界。用 guard 字节检查最终输出界限和拒绝时没有 argv/launch 发布；保留合法 encoder 的逐参数 roundtrip。

修复验证的 Vec/RefCell seam 完全使用安全索引，记录真实模拟写入地址；受影响 PM 已交叉构建，合法旧 POC encoder 和调用次序已核对。没有执行修复后的 PM guest、真实 VA store、错地址或 UB；host 证据不能代签 formal C5 运行。具体见 [执行记录](evidence/results.md)。
