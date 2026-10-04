# C5 首用户、认证与 exact workspace admission — 设计

## Status

PROPOSED；现有权威继续有效。建议在对应架构/规格门关闭前不能作为生产实现授权。

## Context
权威：[identity](../../../docs/architecture/system-services/identity-and-credentials.md)、[credential profile](../../../docs/interfaces/service-protocols/credential-security-v1.0.md)、既有creation/enrollment/membership格式与D128。
前置A/B/C。D139已消歧SecretBuffer跨服务只Move，Credential本地KDF才借映射；正文两处已同步。
[D3蓝图设计](../c5-service-startup-blueprint/design.md)按D135将本项放在基础OSReady后的系统服务/激活阶段。用户已确认默认加载器独立常驻、M1以登录服务节点接入D128 typed内部流程，步骤级编排后置；D139固定Terminal内login-control承载并发布交互门。D134规定下次启动替换，不允许绕过认证/admission/StartCommit门。

## Decisions
推荐Terminal采集到一次性Sensitive/NoDump/NoClone/ScrubOnRelease buffer，launcher不可映射；owner通过Move交Credential，KDF内部仅借用受保护映射；完成/失败/取消/D90皆scrub。该消歧必须先确认并回写正文。
1. Credential经窄Identity resolver解析用户名；unknown-user/bad-password按已定profile等价失败。KDF参数消费既有规格，不另选算法或无界并发。
2. Enrollment核空库、trusted seat、CryptoReady、exact初始normal generation及bootstrap permit。Credential Prepared→Identity Head CAS提交UserCreatedFact/初始membership并消费permit→Credential Active。丢回复查原journal，不新建UserId。
3. enroll成功返回正常登录；已有verifier验证不误加CryptoReady前置，rotation/enrollment仍需安全熵。
4. session绑定UserId、credential/authentication/endpoint/machine epoch、seat/deadline/assurance；跨gateway重封局部引用，不能持久token恢复权限。
5. Identity在admission消费点联合核账户state/session/direct membership/exact generation。disable/revoke先提交则拒绝；admission先提交不伪造进程回滚，后续敏感操作重核epoch。
6. assembler消费一次性admission派生窄LaunchAuthority，PM不填身份，shell不获完整认证session或bootstrap permit。loop由Terminal的login-control逻辑模块承担，按D139消费两个Audit checkpoint和支持服务；assembler只消费admission，loader不接触secret。
7. attempt可变控制状态由选定执行器在内存管理，业务授权仍由原owner handles表达，持久的只有业务提交。pre-Start撤prepare并scrub；post-Start经F/G走D90，不回滚已提交用户。
8. rotate/disable/revoke需独立敏感授权；旧session失效，重启只恢复record不恢复会话。unknown raw效果按原契约fail-stop/下代恢复。

## Interface Gate
补Identity/Credential runtime协议，不将只读recovery协议冒充登录：op/rights、secret生命周期、session/admission、deadline/cancel/epoch、空库CAS、retention/replay、限速/KDF真实页预算。新增类型必须有独立所有权/生命周期。

## Validation
secret不进argv/env/VFS/log/scrollback/dump；真实KDF、等价失败、并发enrollment、每持久点掉电、同token重放、disable/revoke竞争、旧session/错代拒绝、无熵secure拒绝。guest经真实登录取得admission，host自造会话只算机制。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出D1, D2, D3, D4的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
