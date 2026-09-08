# Package service requirements v1.0

> 2026-09-09，按用户授权采用推荐方案。语义归属为IPC §2.16、workspace §2.2和Package Store §2.12。
> 本规范只固定完整ordinary manifest中的ServiceRequirements表，不定义provider选择或接口发布。
> 唯一wire实现：`crates/shared/src/package_service_requirements.rs`，host与VU共同使用。

## 身份和匹配

一条声明由非零`InterfaceId:[u64;2]`、非零`InterfaceRevision:u32`与非零32-byte
`contract_digest`组成。InterfaceId复用现有服务接口的两个word表示，wire依次为word0、word1，
各按little-endian编码；不能复用EntryContractId、PackageId、内容slot或OperationId。

v1要求exact revision和完整契约相等，不做版本区间、operation子集或optional服务求解。
同一consumer对同一InterfaceId只有一条声明；两个不同consumer仍可绑定不同provider。
所有声明都必须在装配时满足，缺失不能延迟到首次调用时查找或自动启用。增加optional或
operation子集需要明确的缺席/权限语义和新格式决策，不能给reserved bits增加隐含含义。

`contract_digest`绑定完整canonical interface contract，包括request/reply、operation/mode/
call-kind、attachment结构及协议语义。它不等于已有304-byte effective InvocationPolicyRule
集合的摘要：该集合同时包含CPU/内存/I/O、outstanding、deadline等部署决策。
完整编码及摘要域由[interface-contract v1.0](interface-contract-v1.0.md)固定；本表parser只校验
字段结构，provider的完整contract须另行parse并重算摘要，不把非零摘要当作协议验证结果。不存在“相同InterfaceId即可接受不同contract”的宽松路径。

服务声明不指定provider PackageId、版本、revision、进程、realm、Endpoint或初始grant。
Package Store核对候选包真实ProvidedInterface；Assembler再按workspace/capability/resource
policy选择exact provider instance，写入`ServiceBindings(consumer, InterfaceId)`。
需要约束provider来源/信任的部署放在装配策略，不把该选择塞回consumer内容身份。
完整contract相等只满足结构条件，不能授予其中全部操作的调用权。

## Canonical wire

最多64条，固定24-byte header、56-byte record，总长最多3,608 bytes。全表按
`(InterfaceId.word0, InterfaceId.word1)`的**数值字典序**严格递增；不能按LE bytes排序。
没有对齐要求、隐式padding、TLV、尾随区域或兼容回退。

| header offset | bytes | 值 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSSREQ1` |
| 8 | 2 | schema major=1 |
| 10 | 2 | header bytes=24 |
| 12 | 4 | total=24+count×56，且等于完整输入长度 |
| 16 | 4 | count，0–64 |
| 20 | 2 | record bytes=56 |
| 22 | 2 | reserved=0 |

| record offset | bytes | 值 |
| --- | --- | --- |
| 0 | 8 | InterfaceId.word0 |
| 8 | 8 | InterfaceId.word1；两个word不可同时为零 |
| 16 | 4 | exact InterfaceRevision，非零 |
| 20 | 4 | reserved=0 |
| 24 | 32 | exact contract_digest，非零 |

空表仍含完整header。未知schema/size、非零reserved、重复/乱序、零ID/revision/digest、
超count/总长、截断或任何trailing bytes均拒绝。解析先限制count再计算长度。
encoder在任何写入之前完成容量、全部record及顺序检查；任何失败保持整个output不变，
成功只修改返回长度内的prefix。错误之间不规定优先级。

## 验收与边界

独立fixture为136 bytes：两条ID分别是`[0x0102030405060708,1]`与
`[0x0102030405060708,2]`，revision分别3/5，digest为重复0x11/0x22的测试值。
它不是已验证真实接口或provider的证据。逐字段decode和独立encode必须与fixture相等；
另覆盖全部截断位置、尾随、格式字段、顺序、64/65容量和失败零写入。

本表和内容依赖表分别进入完整manifest的canonical自身身份。完整manifest/真实provider contract/Native
验证、PackageRevision重算、两个合法provider closure的identity corpus仍是4.2的开放门。
本规范不改变C3 SYSTEM root的空requirements及身份，不安装kernel policy或创建Endpoint。
