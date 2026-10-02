## Context

Identity C4 Entry 先核 StartupData/ProcessSelf、取得 exact MM Ordinary owner 页、从 sealed raw domain 2 捕获 Head 并恢复全部原记录，再 Ready 和处理只读请求。CallerPolicy 在历史查询与 mapped Buffer 操作前核对本代直接 Credential/assembler caller。它没有创建或认证用户的 operation。

协议仍将几次早期静态切片的剩余接线写成现在时，且 descriptor ceiling、Ready 摘要域和窗口数字与已有裁决冲突。文档必须让下一实施者得到唯一合同，不能为了沿用旧数字另造兼容分支。

## Goals / Non-Goals

固定现行 Identity descriptor、Ready 和仿真窗口的说明，并据可定位源码与原 C4 证据同步当前边界。本项不改变实现行为、record/wire revision、恢复容量、CPU/queue/I/O 预算、phase 状态或 C5 apply。

## Decisions

1. attachment ceiling 保持 1，与 encoder 和 policy 一起核验；depth/reserved 保持 0。明确 Handle Borrow 与 Ordinary WriteTransferred bulk 分别负责的边界，不把 ceiling 写成无限操作或 owner 权限。
2. ReadyContract 摘要域同步为 `ScriptOS Identity Recovery ReadyContract v2\0`；服务 InterfaceRevision、SOSIRO01/record v1 和 grant revision 保持各自现行值，不将摘要域修订误传播到所有版本字段。
3. receive/raw/call 数字仅同步既有授权常量。保留 BootMonotonic/ClockEpoch、checked deadline、同请求重试和失败收尾约束；不换算成跨机器毫秒，不因仿真宽窗延长旧业务事务。
4. 当前证据按三层描述：既有 host codec/history/adapter corpus；真实 C4 空库、只读 consumer、重启和根死亡证据；未开放的 C5 trusted enrollment/authentication/admission。C4 新盘/重启的空历史不能代签 guest 非空账户历史或完整账户生命周期。
5. mapped Buffer 的说明对应实际顺序：先授权并在本地存储完成只读编码；成功时以当前 DescribeLocalWindow 验证 RW 范围，紧接有界 copy 和 ReplyCommit，不让指针跨 trap 保留。失败无 body，NotFound 只来自完整实际 Head 中缺少该 creation event。
6. 只修 Identity 的明确当前证据段；保留创建操作仍须 current permit/Credential source/目标 rights 的要求，以及账户变更、membership 变更、撤销与登录的剩余门。不泛化为“身份系统已完成”。

## Risks / Trade-offs

host adapter 使用可控 TrapCall 与本地测试页，不能认证合成 Receive 投影、CSR 或真实端点。原 C4 guest 仅证明无用户恢复/查询闭包。当前审计不重编 cross、不运行新 QEMU，也不将 host passed/ignored 数量折算成生产账户可用性；窗口和 Ready 的原授权必须沿既有裁决和唯一 machine projection核对。
