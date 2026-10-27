# ScriptOS Native kernel ABI v30.0

Native revision30硬切，未改条款继承[v28.0](native-abi-v28.0.md)。本版包含此前revision29的可信Clock频率接线，以及provider-owned ServiceReference。ELF notes、SDK、PM和formal路由必须使用同一revision。当前源码尚未形成这一版的完整签名Guest验收。

## Clock Now v2

Clock interface revision2、operation-set `0x534f53434c4b0002`，Now成功为`[ticks, ClockEpoch, ticks_per_second]`。epoch为非零u32，frequency为正数；SDK的`seconds_to_ticks`执行checked multiplication。原ticks/deadline语义不变。

frequency只来自FDT `/cpus/timebase-frequency`的正数4-byte字段，进入原PlatformInventory canonical digest v2，经原InventoryBound事实和protected handoff带入generation ledger及BootRoot/ordinary Clock binding。BootPrivateHandoffPage硬切v3 / `SOSBHP03`，原reserved bytes216..224保存u64 frequency，总页长4096B不变。缺失或零值不能完成生产binding；没有QEMU频率fallback。

## ServiceReference

HandleType22，表示普通provider签发的局部generational对象引用。它与原Endpoint/Namespace共用EndpointArena及HandleTable，不另设arena或业务registry；原Endpoint generation/epoch与provider Live StartFact约束其发行者。Session/admission字段及一次性业务消费由对应服务负责。

- Mint：实际provider以自己持有的Endpoint RECEIVE调用`0xffffff12`，Blocking，无inline/attachment，有限deadline。immutable descriptor固定128B，前6个u64为local key、interface两word、rights、operation budget、delegation depth；后10个u64是issuer提供的immutable公共facts。内核不解释业务字段。deadline不能超过原provider grant。成功`[ServiceReference handle,0,0]`。
- Resolve：operation1，Blocking，inline为`[required_rights, facts_output_va]`，64B immutable descriptor为原CallerSource48B及interface16B。内核验证真实cap、deadline/revocation、发行Endpoint及当前checked-source provider，再与consumer固定的issuer/interface比较。原uaccess复制80B公共facts，成功`[local_key,80,0]`。复制的key/facts不能代替权柄。
- Revoke：operation2，无inline/descriptor/attachment，零deadline。仅发行provider的actual current process可使exact ref自身stamp由1推进到2；重复幂等，不恢复旧grant。issuer应保留Mint的owner ref，通过原Reply Delegate/DelegateExact交付窄client引用。

Borrow、Move、Delegate和Reply结果交付沿原IPC保留/escrow/terminal规则；公开Duplicate拒绝。provider死亡、Endpoint代际变化或Revoke后禁止新使用。Close和D90仍可排空失效引用，最后一个引用归还原Endpoint保留。对象不上盘；本机跨kernel export/proxy尚未由本版接线，不能把裸handle或facts放入通道当成权限。

Resolve得到的是当前观察。Identity必须把最终session有效性检查接入真实admission消费点；分开的Resolve与后续Mint不具备联合原子性。该业务出口尚未由上述机械对象代签。

Credential interface revision2在同一Endpoint增加VerifyLogin2，Secret输入仍沿原Move/Consume规则。成功结果只附一个Session1 ServiceReference（`[0x534f53534553534e,1]`、READ_USE=1、DelegateExact、depth0）；issuer保留原引用用于Revoke。80B facts及持久比较/重放语义见[Credential security](../service-protocols/credential-security-v1.0.md#d3-native-verify-与单-seat-sessionreference)。这不是WorkspaceAdmission或User LaunchAuthority。

## Identity窄认证查询

Identity interface revision3、operation-set `0x534f534944450003`，原5项操作后新增ResolveForAuthentication6。descriptor为offset/login byte length两word，附原Ordinary Buffer Borrow RW，budget1。只有固定Credential CallerSource edge可调用。一个最终Describe作用域内读取至多64B UTF-8名字、查询原RecoveredHistory最新Created/Active记录并写原Observation；无Raw mutation、密码或verifier输出。NotFound仅向该可信consumer返回，普通登录client不因此获得枚举接口。
