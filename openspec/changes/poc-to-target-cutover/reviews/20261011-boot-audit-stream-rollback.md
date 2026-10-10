# AuditStream 启动回滚的typed preflight缺口

状态：原缺口已由C7 task2.1独立修复并通过有限Host/RV64验收；不混入C5 task2.1u。以下原调用链的行号为登记时源码。

## 原调用链

`boot_materializer.rs:7897–7975`的`preflight_complete_initial_handle_cleanup`
没有AuditStream分支；默认路径在7953–7973调用`endpoints.current_revocation`。
EndpointAuthority只接受Endpoint object，因此实际stream在此返回WrongHandleType。
SYSTEM Audit的初始表确有stream，materializer在3690–3708 mint并纳入producer
journal，4176–4179 staging后推进为Prepared；它是原InvocationArena的typed owner。

producer discard在7798先经过上述整图preflight，之后7825–7828正确的
`invocations.preflight_audit_unpublished_return`无法到达。BootStaged normalization
的4237/4280也沿同一前置；boot_runtime在2343–2353遇到normalization错误后不再
进入2356的pages cleanup。这里确认的是失败路径缺口，不推断正常成功启动失败，
也不宣称已发生guest泄漏或其它内部故障。

## 最小修复与验收

复用原InvocationArena对Minted/Prepared stream的return/preflight和BootObjectRouter
现有AuditStream release；不得跳过preflight、接受Active/stale或新增owner registry。
保持整图检查完成后才开始mutation，以及所有producer的逆序归还。独立验收至少核：
mint后后续producer失败、全部producer prepared abort、含stream的BootStaged abort，
以及stale/Active stream时全部对象/handle/journal零修改。没有ABI/profile或预算变更。

独立review的原paired metadata receipt：
`target/evidence/root-f1-initial-authority-owner-review-v212/receipt.json`，11544 bytes，
SHA-256 `5ef30f75d59ecf0c660caf1216691da9b2646c3799145c35ab04e4e925619415`。
11个原文件均完整读取并配对核字节/摘要，receipt原样另存于外部
`/Users/lordcasser/workspace/scriptos-evidence/c5-native-system-authority-20261011-v1/debt-review/owner-review-v212.json`。
该审查未执行产品测试或VM；登记时boot_generation的已读回滚fixture没有stream，故该
历史回执不能代签新增stream测试。正常SYSTEM9成功门和既有历史证据保持，完整F1/F2/M1继续开放。

## 2026-10-11 独立修复

三处原cleanup入口均传同一InvocationArena，AuditStream只走原exact unpublished-return
preflight；原第二次typed检查、整图preflight及逆序release保留。五个authenticated
synthetic M1-local Host consumer测试覆盖上述四路径，Active使用原lifecycle生成的
StartFact及真实activation，并直接核完整cleanup helper，避免只测到外层已启动拒绝。
三个成功回滚用例继续原page rollback，stale/Active拒绝不冒充页或D90回收。

Host2377/0/8、649同源Native67原producer20calls/17binaries、Native13及两侧
kernel53/HS13资源门通过，生产ABI/profile/预算未改。独立v216结论
`ACCEPT_FINITE_C7_2_1_AUDIT_STREAM_TYPED_ROLLBACK`，原receipt13643 bytes /
`75b46941f99bc27baa5c4d5396b70c79a0b6cf9e622525944eb289228e01d641`。
实际源码/失败历史、原cache完整读取后的2.69GB清理、667文件pre/post保全及metadata-only
外部副本见[实施证据](../../c7-m1-production-cutover/evidence/20261011-audit-stream-rollback.md)。
此项关闭原typed preflight缺口，不提供Guest失败路径或完整OS/M1验收。
