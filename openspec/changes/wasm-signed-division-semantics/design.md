## Context

解析与执行核心是零依赖、固定数组的旧MVP子集；`run`接受caller提供的值栈、内存和import闭包，返回指令计数或结构化Error。i32值在u64栈内经截断与sign extension表达，i64使用完整64位。正式runtime crate尚无公共API，Native code closure明确拒绝Wasm executable；修复不为旧模块添加正式承载路径。

## Goals / Non-Goals

修正两个已支持signed division指令的可复验语义，并保留结构化trap出口。完整Core/WIT兼容、验证器、未知section政策、host-call等待、memory.grow、调度与D90均不属于这项最小闭环；这些不是signed division的替代验收。

## Decisions

1. 在相应位宽的signed解释后检查除法结果是否可表示；除零或溢出映射为原 `Error::Trap`，不能由Rust panic或wrap充当Wasm结果。优先复用整数checked operation，不为两个分支添加算术manager或新Error分类。
2. i32以截断后的i32 operands判断，成功商沿原sign extension规则入栈；i64保留原位宽。不要将对u64原始栈字节的直接比较误当i32数值检查。
3. signed remainder不共用division的溢出拒绝。`MIN % -1`合法为0；除零仍trap。定向回归覆盖两种位宽的MIN/-1、除零、普通正负除法及余数，必要输出经测试捕获import校验，不以“程序未崩溃”代替结果正确。
4. 使用合法Core模块穿过真实parse/run。独立engine仅为审计oracle，不新增运行期依赖；现有4项fixture回归与manifest格式测试分别标注证据层级。后续正式Core engine沿WASM-1重用数值corpus，不能据这些host结果勾选Component、D90、T1–T5或普通应用。

## Risks / Trade-offs

当前parse不是untrusted validator，Module字段可直接构造；这类入口约束须继续明确，但不是本次有效模块溢出偏差的理由。旧数值注释/fixture长度说明也有历史漂移，按原删除与证据范围保留，不借本项批量重写旧服务。当前实验控制只比较trap/return，不能当完整数值运算符合性证明。
