# Credential enrollment journal v1

本日志把[CredentialRecord](credential-record-v1.0.md)纳入Credential独占domain 3的唯一Head。
它只覆盖用户创建时的初始enrollment；尝试、轮换和已激活凭据撤销上线前必须扩展同一条
提交链及恢复规则，不另建可见Head，也不跳过未知事件。本格式不返回verifier或其raw引用
给Identity：服务间准备结果仍只有经过来源检查的CredentialId/Generation。

## 两个服务的提交点

Identity先按其[创建日志](identity-creation-journal-v1.0.md)提交Prepare，持久预留UserId。
Credential通过当前窄resolver核对该候选和当前授权，按security profile准备新verifier，
选择本Credential Head高水位checked加一的CredentialId。新版本generation 1、ChangedSequence 1、
State Prepared、EMPTY failure window；完整record和journal ObjectPut后，以原Head RefCAS
发布Prepared。只有这次CAS持久后才可以对外返回准备tuple；此前的孤立对象不预留ID或授予权限。

随后仅有两条终结路径：

- Identity Created已进入它的Head：Credential核对同一候选和准备tuple，写相同版本的Active/
  ChangedSequence 2记录，将Activated纳入Credential Head后完成激活。
- Identity Aborted已进入它的Head：Credential写同版本Revoked/ChangedSequence 2，以Aborted
  纳入Credential Head，保留并烧掉CredentialId，不能将它分配给下一次创建。

激活前的Identity Created仍是用户创建的唯一提交事实；Credential未激活时不开放verify。
Credential不能通过自己Abort回滚已Created用户，也不能凭取消/超时而伪造Identity Aborted。
Identity仍Prepare时，Credential保持Prepared并在当前权限下重试/查询。新bootstrap等待旧
Prepared按Identity结果收尾，不能用新token绕过。原UserId与CredentialId各自分配，不要求相等。

M1单writer、单未终结enrollment。tuple及结果丢回复时沿原Head查历史，返回原记录；同一
Identity store/UserId只能首次准备一次，不能给同一创建候选重新编号、换salt或换verifier。
所有记录/日志及其本domain claims保留；对象扫描、RAM状态或latest-only raw receipt不能
替代原Head历史。raw child操作号来自实际anchor checked加一，与业务sequence严格分开。
未知持久效果丢弃owner并停机，下代按原mount/RecoverOpen恢复，不用新操作号盲重试。

## Canonical wire

固定160 bytes，整数little-endian；最后没有可变payload，MBZ为零，未知tag/额外bytes拒绝。
Head Ref key为BLAKE3(`ScriptOS Credential Journal Head v1\0`)，作用域仅本Credential domain。

| offset | bytes | 内容 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSCEJ01` |
| 8 | 2 | wire revision 1 |
| 10 | 2 | exact bytes 160 |
| 12 | 1 | Prepared=1、Activated=2、Aborted=3 |
| 13 | 3 | MBZ |
| 16 | 8 | 非零journal sequence，非raw Ref sequence |
| 24 | 8 | 非零CredentialId，同时为当前分配高水位 |
| 32 | 32 | 前一Credential journal原raw ObjectId，只有sequence 1为零 |
| 64 | 32 | 非零Credential raw store id |
| 96 | 32 | 非零完整CredentialRecord raw ObjectId |
| 128 | 32 | 非零原Identity journal事件raw ObjectId |

Prepared使用奇数sequence，terminal用偶数。genesis为sequence 1/Prepared/CredentialId 1；
后继sequence精确checked加一。Prepared必须留有terminal ordinal，故拒绝u64::MAX。
terminal后新Prepared的CredentialId精确checked加一；ID耗尽失败，不回绕复用。

identity_event是外部authority的原事件引用，不是Credential domain中可直接read的对象。
其完整journal/UserRecord bytes由当前Identity resolver提供，resolver必须证明事件来自
实际已恢复Head历史；旧generation、错误store和Head之外的合法孤立对象均拒绝。历史事件
不必等于当前Head最后一条，但必须仍在完整链内。Credential不为这些引用取得domain 2权限。

## 共享检查与真实恢复边界

HistoryEntry先限长解析完整journal/CredentialRecord/Identity事件，再计算原raw hash；
要求本journal的凭据引用/id、初始generation/ChangedSequence、EMPTY window和phase/state
一致，并复用原Credential/Identity创建绑定。三种日志phase分别要求Identity的Prepare、
Created、Aborted。原UserRecord通过其完整hash、UserId、初始Active/revision和来源类型核对。

Prepared到terminal同时调用原Credential同版本检查与Identity相邻检查：不可变salt/verifier、
用户/来源/token不变，Identity terminal必须直接接原Prepare，不能调换另一个创建事件。
完整历史检查独立expected Credential store/Head、genesis、全部链接/顺序及候选不重复。
借用调用方的有界记录，无分配、无第二个索引；二次遍历受max_records约束，取数前还有
调用方自己的读预算。缺页、缺前缀/尾部或预算不足不能返回空库，None只表示已验证的Head缺席。

HistorySummary报告latest与active_credentials，只覆盖v1 enrollment链内部状态，不是
CryptoReady、session或bootstrap许可。来源Head证明、当前权限、secret class、raw claims
和运行Endpoint仍由实际服务核验；即便本地链接全部通过，也不能将孤立Identity Created
用作激活依据。初始发布的ID来源及完整重复查询必须以同一历史检查为基础。

临时§146的host corpus使用原raw ObjectPut/RefCAS/Write/Flush与完整mount/RecoverOpen。
两个domain各自保留实际Head，解析Identity完整历史后才为Credential提供事件；四个
Credential Head提交点的64个中断快照恢复为旧值或新值。另注入合法但未进入Identity Head
的Created和对应Activated，在原raw恢复后仍拒绝。此证据不覆盖target Endpoint授权、
SystemSecret暂存/栈擦除或真实KDF；合成verifier不代表新建了运行用户/凭据。
