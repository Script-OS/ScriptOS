# MM DMA request identity 独立复审证据

修复 38ef6ab3，coherent Git 基线 a0a3c00e。原四项 task 在[20 项报告](../../20261005-mm-dma-request-recheck.md)范围限定接受。

`bundle.tar.gz` 保存 554 text、11 个既有测试输入和目标 JSON、32 份 owner/合同冻结记录、host 原命令和输出、一次有原因的容量补验、完整 C4 Native MM ELF、symbols/stack/objdump/graph/depth 和原 verifier 片段。`manifest.json` 校验每成员与 archive 的 SHA-256/字节数。

仓库根执行 `python3 openspec/changes/poc-to-target-cutover/reviews/evidence/dma-request-recheck-20261005/verify.py --current` 复核归档及当前主审自有报告和导航，不要求实现方原文档永久不变。

主回归 76 执行/62 唯一，另一次容量补验后总计 77/62；registry/journal 490,800/34,816 bytes，Native MM ELF `_start` 20,656/131,072。MM 本地 admission 与 kernel 原 op5 夹具分别执行；无完整 Endpoint→MM→op5 guest、全 formal gate、签名/QEMU/硬件 DMA 或普通app-deps验收。并行 Native unsafe 改动没有混入测试基线。
