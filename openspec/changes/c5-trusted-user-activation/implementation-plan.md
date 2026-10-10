# Implementation Plan: 真实身份与首次激活

> 状态：DESIGN HANDOFF READY / runtime NOT IMPLEMENTED。本文件是umbrella plan的逐片展开，不是第二份进度账本。当前只交付架构和实施方案；实施时从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/system-services/src/bin/identity.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/system-services/src/bin/credential.rs`
- `crates/system-services/src/identity_runtime.rs`
- `crates/system-services/src/credential_runtime.rs`
- `docs/interfaces/service-protocols/identity-recovery-v1.0.md`
- `docs/interfaces/service-protocols/credential-security-v1.0.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/shared/src/identity_activation.rs`
- `docs/interfaces/service-protocols/identity-activation-v1.0.md`

## Ordered slices

### D1 — SecretBuffer与实际KDF

| 项目 | 合同 |
|---|---|
| 前置 | D139 Move规则；C3采集接口、现有Credential security profile |
| 交付与提交点 | 跨服务只Move，Credential本地借映射；定SecretBuffer rights/限长/NoDump/NoClone/scrub和credential操作唯一codec，接实际Argon2id参数/内存及Entropy salt来源。参数沿当前规范，测真实栈/heap而不另拍KDF强度。 |
| 拒绝/失败/恢复 | 无CryptoReady拒绝enroll/rotate；普通日志/环境/审计无秘密；取消/死亡/参数超限scrub；已有verifier验证不误要求新salt，未知用户和错密码等价失败。 |
| 必须验收 | T1正式KDF向量/错误等价/secret custody，T2heap/stack；T3真实输入→KDF→销毁，T4无熵拒绝新建、失败路径无残留。 |
| 交接给 | D2/D3、C3 |

### D2 — 首次enrollment持久事务

| 项目 | 合同 |
|---|---|
| 前置 | D1；SYSTEM raw/Identity/Credential普通服务由F2/BP3启动；B4提供exact normal generation |
| 交付与提交点 | 复用Prepared credential→Identity UserCreatedFact与membership CAS→Credential Active journal。bootstrap permit只给可信seat，绑定真实normal generation；重试原operation，成功返回登录，不直接启动应用。machine policy对真实初始owner分别签启动配置/电源管理grant。 |
| 拒绝/失败/恢复 | 非空库/重复创建/旧permit/假generation拒绝；各阶段回复丢失和进程死亡按原journal恢复；不能以固定UserId补失败结果。 |
| 必须验收 | T1每持久点恢复与并发first-winner；T3真实非空secret首次创建；T6原盘回读User/membership/verifier绑定、enroll成功后仍需Verify。 |
| 交接给 | D3/D4、BP2管理调用、I1权限 |

### D3 — 认证会话、admission与撤销

| 项目 | 合同 |
|---|---|
| 前置 | D1/D2及原Identity/credential epoch合同 |
| 交付与提交点 | 实现Verify、session查询/撤销、rotate/disable和exact WorkspaceAdmission；会话只给login-control，给assembler一次性窄admission。所有epoch及当前account/membership在真实commit边界重验；不复制会话到snapshot。 |
| 拒绝/失败/恢复 | wrong user/workspace、过期/已消费/撤销session、rotate/disable竞争拒绝；内部未知提交查询原operation，不重建凭据；失败不影响基础OS健康。 |
| 必须验收 | T1期限边界/消费重放/撤销竞争；T3正常与失败登录、rotate后旧会话拒绝；T6新boot不复活旧session。 |
| 交接给 | D4、F3；J身份矩阵 |

### D4 — Terminal typed激活到普通shell

| 项目 | 合同 |
|---|---|
| 前置 | A4、B4、C4、D3、E2/E3、F2；机制接口和admission出口具备后，与F3及G1最小原shell consumer同批实现 |
| 交付与提交点 | Terminal核两侧checkpoint/支持服务后开门；每attempt Verify→admission→normal assembler namespace/env/stdio准备→shell StartCommit→ControllerReady→attach。首shell用machine批准immutable包；不等用户Promote能力。逐阶段保存原operation并可查询结果。 |
| 拒绝/失败/恢复 | pre-Start撤准备、post-Start走D90；登录/启动失败清秘密回可信入口；shell exit关闭session/overlay及BoundToLauncher子项后回登录，不关机或自动重启shell。 |
| 必须验收 | 与F3/G1使用同一真实shell联合验收：T3首次真实用户登录/命令/exit/relogin；T4每交接处失败与reply-loss无双Start/旧输入；T6重启重新认证，缺任一门不得启动用户。三者分别满足各自全部门后才关闭各自切片。 |
| 交接给 | F3/G1联合验收出口、G2/G3、J1 |

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
