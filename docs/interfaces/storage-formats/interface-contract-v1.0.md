# Package interface contract v1.0

> 2026-09-09，按用户授权采用推荐方案。语义归属：IPC §2.16及Package Store §2.12。
> 唯一wire源为`crates/shared/src/interface_contract.rs`。这是包内ProvidedInterface的完整内容声明，
> 不是kernel PolicySet、verified provider事实或Endpoint授权。C4完整manifest外层仍待闭合。

## 结构与业务声明

契约同时包含可机械检查的transport操作表，以及每项操作的十个完整协议栏目。两部分都进入
同一个摘要，不能用URL、路径或另一枚未核对digest替代协议内容。字段布局、错误和业务行为
由服务自己的typed codec/实现执行；本parser只证明格式合法，不证明实现遵守文本，不自动
生成RPC stub或向内核安装规则。信任仍须provenance及admission policy，不能由格式有效推导。

十栏不是任意附注：作者必须提供自包含规范，且其字段/操作与transport表一致。缺栏目、空值
或非法编码由parser拒绝；描述不完整、互相矛盾或实现不符不能被格式校验代签。本文不引入
通用RPC IDL编译器或业务逻辑验证器，也不把schema文字作为运行期授权表达式解释。

`InterfaceId`为既有两个u64，revision非零u32；kernel ABI固定为当前6，以固定inline/descriptor/
attachment词汇。ProvidedInterface与ServiceRequirements匹配exact ID/revision及完整contract摘要。
本文的schema1与kernel ABI6是不同revision域；未来ABI变更必须显式更新消费规则，不能静默接受。

包只声明结构grant上限、operation units的业务解释及bulk custody语义。CPU、resident pages、
I/O、outstanding、实际deadline、计费operation_units数量和系统delegation ceiling仍是部署策略。
不得把已有304-byte `InvocationPolicyRuleProfile`当成此契约，也不以零预算占位代替分层。

## 操作语义和约束

`semantics:u8`取1=Invoke、2=Send、3=StreamControl，其余拒绝。这是业务语义，不能直接套用
kernel `InvokeMode`数值：Invoke/StreamControl映射Start，Send映射Send，Receive/Blocking不是
provider业务操作。StreamControl用普通有Reply的control call建立/控制有界stream，不新增syscall；
后续Send/Invoke可在Stream栏说明与已建立stream的关系，不因不叫StreamControl就禁止参与stream。

按`(OperationId, mapped kernel mode, call_kind)`严格递增。OperationId合法范围1..0xfffffeff，
call_kind为Own0或Delegated1；Send只允许Own。Invoke与StreamControl不能对同一operation/call-kind
给出重复dispatch key。一个interface必须有1–16条规则，禁止空/deny-all占位。

request的inline/descriptor为含上下界的范围，分别不能超过2/16 words；request attachment为
exact count，最多8项。reply inline为0–2 words的范围，reply attachment为0–8项的范围；每个
合法count使用位置表的prefix，业务成功/错误各用什么形状须在Reply/Errors栏逐项写清。这里的
reply指provider reply，不把通用transport failure变成provider status。result没有descriptor words。
Send的reply范围/count必须全零，Reply栏必须精确为`none\n`。

每个active attachment固定HandleType、允许transfer modes、rights/operation-budget/delegation-depth
结构上限，不能表达实际handle、deadline或来源。有效grant只能由authority再按来源与装配策略收窄。
request Send及所有reply均禁止Borrow；reply只可能Move/Delegate/DelegateExact。未知HandleType/
transfer mask拒绝。Buffer request必须exact Borrow，一项operation至多一个，且要求非NoBulk的
terminal disposition；没有Buffer request时必须NoBulk。reply Buffer的真实性/可转移性仍受
实际authority/profile约束，格式有效不豁免这些检查。

bulk disposition复用0=NoBulk、1=ReturnOnAnyTerminal、2=RestoreOnProviderReplyElseRevoke；
必须与安装的effective request规则全等，不允许通过部署修改buffer终态语义。

## Canonical wire

全部整数little-endian，无隐式padding，无对齐要求。布局为64-byte header、count条408-byte
operation record，随后是protocol区域。protocol区域最多65,536 bytes（包含所有length prefix），
整个契约最多72,128 bytes。没有TLV、变长record或尾随扩展。

| header offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSIFC01` |
| 8 | 2 | schema=1 |
| 10 | 2 | header bytes=64 |
| 12 | 4 | total bytes，必须等于输入全长和下述布局之和 |
| 16 | 16 | InterfaceId word0/word1，各u64，不能同时零 |
| 32 | 4 | InterfaceRevision，非零 |
| 36 | 4 | KernelABIRevision=6 |
| 40 | 2 | operation count，1–16 |
| 42 | 2 | operation bytes=408 |
| 44 | 4 | protocol bytes，包含全部栏目长度和文字 |
| 48 | 16 | reserved=0 |

| operation offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 4 | OperationId |
| 4 | 1 | semantics |
| 5 | 1 | call_kind |
| 6 | 1 | bulk terminal disposition |
| 7 | 1 | reserved=0 |
| 8 | 2 | request inline min/max |
| 10 | 2 | request descriptor min/max |
| 12 | 1 | request exact attachment count |
| 13 | 2 | reply inline min/max |
| 15 | 2 | reply attachment min/max |
| 17 | 7 | reserved=0 |
| 24 | 192 | request attachment slots，8×24 bytes |
| 216 | 192 | reply attachment slots，8×24 bytes |

24-byte active attachment：HandleType u16@0、transfer mask u8@2、reserved0@3、maximum rights
u64@4、maximum operation budget u64@12、maximum delegation depth u8@20、reserved0@21..24。
request count或reply最大count以外的slots必须**全零wire**；Rust中可用现有Attachment::EMPTY
表示未使用值，但不能把其Endpoint tag写入未使用wire slot。

protocol按operation表顺序，每operation固定十栏，按下表顺序连续编码`u32 byte length + UTF8 bytes`。
不重复编码operation ID，不能跳过未使用栏目；无对应语义时明确填`none\n`。

| index | 栏目 | 必须声明 |
| --- | --- | --- |
| 0 | Request | request字段、取值、保留值、attachment使用方式 |
| 1 | Reply | 各业务结果的字段/count/attachment及有效性条件 |
| 2 | Errors | 闭合业务错误集、错误优先级和失败形状；与transport状态的分界 |
| 3 | Units | operation budget单位的业务解释；不得给出实际部署预算 |
| 4 | Deadline | 如何遵守有效期限、提交前后语义；不是配置deadline数值 |
| 5 | Cancel | 取消与已提交effects的边界、buffer/handle处理 |
| 6 | Replay | 幂等性、重试identity、未知结果或reply-loss处理 |
| 7 | Stream | 无stream时none；否则control/data/credits/ownership/关闭语义，StreamControl不得为none |
| 8 | Rights | 所需操作/typed rights及来源验证；声明不授予权利 |
| 9 | Audit | 必要审计类别、允许记录的事实及隐私限制 |

每栏1–4096 bytes、非纯空白、最后单个LF；禁止开头空行、末尾空行、行尾ASCII空格、BOM、
NUL、CR、TAB及其他ASCII控制字符（LF除外）和DEL。合法UTF8按原bytes承诺，不做Unicode
normalization、trim、换行转换或宽松等价。内容编辑即改变contract身份，这是作者修订契约，
不是由部署自动改写文档。词句自包含性和与实现的对应不能靠UTF8检查证明。

所有结构/保留位、计数、长度、排序和全文必须校验后才能encode写output；失败整块output
保持原值，成功只写返回长度prefix。parse拒绝截断/尾随、未知schema/ABI/enum及不canonical栏目。

## 摘要与机械policy核对

```text
BLAKE3("ScriptOS Interface Contract v1\0"
       || u64LE(complete contract byte length)
       || complete canonical contract bytes)
```

`InterfaceContract::digest`仅对已parse的完整契约提供，`shared/package-format`开启BLAKE3；
默认features仍可no_std解析/编码，无需boot签名依赖。摘要不含trusted标记，不是验签结果。

`OperationContract::allows_request_policy`只检查一条effective request规则：dispatch key、请求
范围/count、附件kind/transfer/grant上限与bulk语义；要求effective policy自身well-formed。
它允许合法部署预算变化，但不证明整个operation set齐全、reply实现、协议文字一致、来源授权
或最终可安装。Assembler仍须完整求交、验证每项资源和授权并原子提交，不能拿这个bool发Endpoint。

## 本次验收

独立1,081-byte golden包含一个自包含的echo协议：完整十栏、显式request/reply形状，没有
provider或authority。它是wire样本，不宣称真实Random或普通Native包已完成promote。
测试覆盖逐字段decode/independent encode、全文与身份/操作漂移改变摘要、ServiceRequirements
携带重算digest、两套合法部署预算不改变contract而effective编码不同、结构放宽/custody漂移拒绝，
以及全部截断、保留值、非法枚举/shape/文本、Send/StreamControl/附件及失败零写入。
