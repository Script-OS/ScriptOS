# C5 服务启动蓝图 — 当前文档窗口任务

> 本tasks只记录本轮已完成的架构转写与交接计划。BP1–BP5的未来实现步骤见[implementation-plan.md](implementation-plan.md)，不在本轮勾选，也不代表生产apply授权。

## 1. D139 document handoff

- [x] 1.1 读取D139与M1运行组成正文，将Foundation/WorkspaceSeed/普通服务图、assembler配置owner、loader职责、Terminal登录控制、显式恢复和故障策略转写入design.md；保留C4为历史迁移事实。
- [x] 1.2 编写BP1–BP5实施交接计划，逐切片记录依赖、现有/计划文件、交付、失败/验收和消费者；明确BP1/BP2 codec可先行、BP3需F2、BP4先SYSTEM后normal。
- [x] 1.3 同步proposal的范围、影响、D139权威引用与未完成状态；将后续runtime步骤留在implementation-plan，不伪称wire、预算或实现完成。

- [x] 1.4 读取zinit固定commit的限定源码并记录平台耦合/合同差异；按用户后续澄清改为设计参考，移除BP1/BP3强制移植前置，同步D139与正文；仅低成本独立代码可选复用，未声称移植或节省实现量已验证。

## 2. Implementation window

BP1–BP5尚未进入执行窗口。具体wire、资源预算、guest运行与同盘恢复均需各自切片真实交付；不得将本轮文档完成当作任何runtime门通过。
