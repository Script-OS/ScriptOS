# CredentialRecord v1

本格式属于Credential独占raw domain 3，执行[security profile v1](../service-protocols/credential-security-v1.0.md)。
Identity不获得该domain读取权，不接收salt/verifier。当前实现严格codec、同verifier版本相邻
检查与Identity创建候选绑定。临时§146的[enrollment日志](credential-enrollment-journal-v1.0.md)
已接完整内部历史与原双domain raw恢复corpus；正式Credential Entry只读恢复已接线，原C4
guest验收限于空库启动/重启与故障回收，合成非空历史的host证据不代签非空secret guest或C5认证。

## Canonical wire

固定256 bytes，所有整数little-endian，MBZ必须为零，拒绝未知type/state/profile及尾随。

| offset | bytes | 内容 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSCRD01` |
| 8 | 2 | wire revision 1 |
| 10 | 2 | exact bytes 256 |
| 12 | 1 | Type=1：PasswordVerifier |
| 13 | 1 | Prepared=1、Active=2、Locked=3、Revoked=4 |
| 14 | 2 | VerifierFormatRevision=1，固定下列profile与UTF-8输入解释 |
| 16 | 8 | 非零CredentialId |
| 24 | 8 | 非零UserId |
| 32 | 8 | 非零CredentialGeneration |
| 40 | 8 | 非零ChangedSequence，与raw操作号/Ref sequence无关 |
| 48 | 32 | 原Identity store id，非零 |
| 80 | 32 | 原创建候选UserRecord raw ObjectId，非零 |
| 112 | 32 | 原UserRecord creation operation token，非零 |
| 144 | 4 | Argon2 type=2（id） |
| 148 | 4 | Argon2 version=0x13 |
| 152 | 4 | memory KiB=65536 |
| 156 | 4 | passes=3 |
| 160 | 4 | lanes=4 |
| 164 | 2 | salt bytes=16 |
| 166 | 2 | verifier bytes=32 |
| 168 | 16 | 完整salt |
| 184 | 32 | 完整verifier |
| 216 | 4 | FailureWindow ClockEpoch |
| 220 | 4 | 连续失败数，0..100 |
| 224 | 8 | last_attempt_ticks |
| 232 | 8 | not_before_ticks |
| 240 | 16 | MBZ |

参数直接编码，不保留opaque参数blob；不论参数升高或降低，只要不是本profile就拒绝，
避免降级和恶意内存/CPU预算扩张。记录不存口令。salt/verifier无零值哨兵，codec不能验证
随机性或KDF输出正确性。两个secret字段在解析结果中借用原bytes，不复制到返回元数据。
RecordInput/CredentialRecord不实现Debug/Copy/普通Eq；encode成功后原owner仍负责完整
secret buffer的分类与擦除。失败预检不改output，成功保留256 bytes之外的尾部。

## 版本、状态与失败窗口

一个`CredentialId/Generation`固定User、Identity store、原创建UserRecord/token及完整
profile/salt/verifier。ChangedSequence在每次已提交状态/窗口修订时checked加一。
`check_same_version_successor`只接受相同不可变绑定及以下相邻状态：

- Prepared → Active或Revoked；
- Active → Active、Locked或Revoked；
- Locked → Revoked；
- Revoked没有同版本后继。

同版本secret比较复用constant_time_eq。exact replay由journal返回原结果，不把相同记录
重放成新ChangedSequence。轮换/重新绑定必须产生新CredentialGeneration及独立获授权操作；
本相邻检查不执行轮换，也不能通过Locked → Active恢复已禁用版本。

失败数为零时，ClockEpoch与两个ticks均须为零，形成唯一EMPTY编码；非零失败数要求非零
ClockEpoch及not_before_ticks > last_attempt_ticks。last_attempt可以是该epoch的tick 0。
Prepared只允许EMPTY；Active失败数小于100；Locked恰为100；Revoked保留合法历史窗口。
这些检查只说明字段一致，不证明退避时长、当前时钟或清零原因。完整尝试journal必须验证
预扣、结果、跨ClockEpoch重设与成功后清零，未知效果不能当作失败数零。

首次发布必须由journal证明Prepared、generation 1、ChangedSequence 1及ID分配来源；
单record解析不能证明它是第一条或最新一条。不能扫描domain对象挑最大sequence，不能因
未找到某条record就开放bootstrap。账户恢复和新generation轮换协议仍保留独立门。

## Identity创建关联

`check_identity_creation`用于Credential消费窄Identity resolver返回的原创建journal与
UserRecord bytes，不允许Credential跨domain直接读Identity存储。调用方先核验当前
Endpoint/代际、独立store和实际Head上的持久事实，不能由这些bytes自证其来源。

检查器复用Identity原UserRecord raw hash/UserId/Active-revision 1/创建来源类型验证，
并核对credential的store/UserRecord/UserId/creation token完全一致。Identity Created必须
同时匹配CredentialId/Generation；Prepare或Aborted只允许关联Prepared或Revoked，拒绝
没有Created却声称Active/Locked。Created关联可接受仍Prepared（待激活）、Active、Locked
或Revoked（后续凭据状态）；检查函数不修改它们，也不签发会话。

这里的UserRecord始终是原创建候选，即使用户以后改名/禁用也不能偷偷替换这个不可变来源。
当前账户状态仍由另一次当前Identity查询控制。该关联检查只用于原创建版本，后续轮换
按独立授权/journal关联当前用户，不能拿旧Created中的原凭据tuple代替新版本提交授权。

Credential先恢复自己的持久事实，再向已Ready的Identity查询，Identity不反向等待它。
初始enrollment已有同一Head日志与host原raw恢复验证；正式只读raw adapter已有受限接线，
attempt/rotation日志和KDF仍待接线。record/相邻检查不证明完整历史、重试结果、来源真实性
或Ready，C4也不因此
生成默认密码或真实credential。
