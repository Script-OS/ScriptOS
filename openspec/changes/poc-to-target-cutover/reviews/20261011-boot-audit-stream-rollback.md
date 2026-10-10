# AuditStream 启动回滚的typed preflight缺口

状态：源码确认、待独立修复及验收；由C7 task2.1登记，不混入当前C5 task2.1u。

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
该审查未执行产品测试或VM；当前boot_generation的已读回滚fixture没有stream，不能
代签这个分支。正常SYSTEM9成功门和既有历史证据保持，完整F1/F2/M1继续开放。
