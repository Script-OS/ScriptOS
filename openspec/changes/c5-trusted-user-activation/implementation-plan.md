# Implementation Plan: 真实身份与首次激活

> 状态：DESIGN HANDOFF READY / D1部分合入，D1与runtime验收未完成。本文件是umbrella plan的逐片展开，不是第二份进度账本；实施证据按切片回填。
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

2026-10-24 原生产路径盘点曾发现 ordinary image/private spec 缺少 security class，bulk lookup/publication 依赖 BootRoot。当前 D1 已把机器批准的 memory class、双 bulk 和 SourceSelection6 exact SourceId+instance 接入 ordinary 路径，分类仍来自批准值；Startup 的 opaque service 配置只传业务参数，不能授予 Secret，也不按 EntryContract ID 或包名分类。Host闭环与签名包证据已取得，完整producer及Guest消费仍待验证。

64 MiB KDF 工作区已接原匿名 reserve/commit/decommit/release 生命周期及 ordinary MM 容量路径，不扩大初始 ELF 常驻窗口；Secret 通过 Move Consume3。Host/RV证据尚不能证明实际Guest的 machine/HS/resident 容量、真实KDF输入链及全路径scrub，因此D1保持开放。

固定 KDF 原语已合入 Native consumer，并复用原 AnonymousMemory reserve/commit/KDF/decommit/release 生命周期；operation sequence 从2续接。Host 脚本1 PASS、RV check RC0，证据见 `/tmp/scriptos-m1-credential-kdf-native-status.md`。该收据只证明原语和内存路径可编译执行。后续 Credential provider 与 Terminal真实输入路径已接入源码；Guest KDF、全路径scrub与CryptoReady仍未实测，D1验收保持开放。

D1 输入清理已覆盖 UART 转移副本：sink 接受 RX 后清理 pump 尾部；Ready公开descriptor经 OrdinaryIdentity 页暂存，KernelByteIO临时区使用 Zeroizing，ring消费后清零。Root匿名桥闭环 Host 用例1 PASS，日志 `/tmp/scriptos-m1-d1-root-anonymous-bridge-test.log`。这些 Host/局部证据未覆盖真实Credential输入链及Guest KDF，不能关闭D1。


本批已合入 D1 的 SourceSelection6 exact SourceId+instance 与 memory class、双 bulk、ordinary MM 匿名64 MiB容量和 Secret Move Consume3；也合入 original anonymous HS unknown 重试/ACK。Root匿名桥闭环用例1 PASS（`/tmp/scriptos-m1-d1-root-anonymous-bridge-test.log`）。gen152 八个普通包已签名，SourceId=`ce5e0b8fb760379c1e8909f40e69a3a3472b189f6776293ff5d7fb7e35c01ed6`；批准布局为 Credential state `0x14000..0x2c000` 与 raw `0x2c000..0x2d000` 属 Secret，Identity response `0x2d000` 属 Ordinary。完整 producer 与 Guest 尚待运行，不能据签名或Host门关闭D1/M1验收。

Native KDF代码及Host/RV检查已通过，Credential provider和Terminal输入链也已接入源码；Guest KDF、实际秘密输入擦除和CryptoReady仍缺Guest证据。D1/M1相关完成勾选保持开放。

D1/D2原生产consumer现已接入：SourceSelection7匿名Secret供给、Terminal/UART Secret栈与Ordinary descriptor页、Credential slot7 EnrollFirst、真实RandomFill盐及Argon2id、原Identity Prepare/Commit与Credential Prepared/Active两次Head CAS。未知提交invalidate原历史并由D90恢复同一operation；收到输入页只在最后Describe后的无trap区间复制/擦除。Host关键reply-loss回归及RV编译已通过，证据分别在 `/tmp/scriptos-m1-credential-activation-status.md`、`/tmp/scriptos-m1-credential-provider-loop-status.md` 和 `/tmp/scriptos-m1-identity-native-route-status.json`。Root完整interface匹配用例1 PASS；原sort proof13测试PASS。

实际gen158普通包已签名；gen160全机producer在SYSTEM MM逐根memory quota处被拒（实际1047/863/1045页，对照原上限1030/1024/1028）；调整virtual/resident上限后的gen161完整离线producer已完成，134217728B raw及Native stack proof见 `openspec/changes/c5-normal-workspace-runtime/evidence/20261023-m1-machine-producer-guest-gate.md`。gen161 Guest仍在运行，`runtime_admission=false`；尚无Guest Ready或真实enrollment结论。gen161阶段的Terminal仍是closed入口；后续源码接入真实seat采集、Verify与admission，见本计划后文。D1的真实输入→KDF→销毁、D2的Guest首用户与同盘恢复都未完成，不能关闭验收。

Credential attempt核心已应用到原 Credential domain3 Head：沿同一 journal 保存 AttemptPending 与实际比较结果的 AttemptFailed/AttemptSucceeded settlement，复用原恢复、RawStore与 CAS owner。固定 dummy verifier 也保存在该 Head；Clock Now2 的 frequency 来自受保护的实际 FDT binding。状态见 `/tmp/scriptos-m1-credential-attempt-status.md`、`/tmp/scriptos-m1-credential-dummy-status.json`、`/tmp/scriptos-m1-clock-rate-status.json`。

VerifyLogin2 已接原 Credential provider：原 Secret Move 输入→Identity4 窄查询→持久预扣→真实64MiB Argon2→持久结算→当前 Identity/NORMAL/Clock 复查→真实 Kernel ServiceReference Mint/ReplyDelegate。单 seat 替换先撤旧引用；持久 Success 重放不重新签发。关键恢复/真实 KDF Host用例1 PASS，RV Credential bin check RC0；Root应用文件与已测私有工作副本逐项 SHA 相同。证据 `/tmp/scriptos-m1-credential-verify-status.json`，Reply cleanup 增量已一并合入。Identity4 Evaluate/Consume、同gate条件Mint和原protected pair导入User LA已合入；admission持有期沿真实session expiry。关键Host及实际RV检查通过，证据为 `/tmp/scriptos-m1-identity-admission-status.json`、`/tmp/scriptos-m1-user-admission-bridge-status.json` 与 `/tmp/scriptos-m1-identity-admission-followup-status.json`。

Terminal 源码现已把固定容量、无回显 collector 接入普通 UART→Terminal 输入循环，支持 enroll/login，调用原 Enroll/Verify provider，并在 Verify 后执行 WorkspaceAdmission Evaluate/Consume；completion/rejection/cancel 会清字段。定向 collector Host 用例1 PASS（`/tmp/scriptos-m1-c3-input-collector-status.json`），Terminal Verify、typed service reference与清理证据仍见上述 Verify/Admission receipts。`terminal_runtime::report_node_ready` 只报告普通服务活性，不发布 `InteractiveGateReady`。C4 Terminal service/seat、Native client 与 NORMAL Assembler user-seat consumer 已进入源码：Assembler 导入原UserAdmission，准备detached Terminal session，启动用户目标，在NodeReady后attach并relay stdio/Ctrl-C，退出时关闭Terminal及peer/authority。此路径没有 ABI32 signed Guest 成功证据。D3/D4仍开放；rotate/disable、InteractiveGateReady与真实首shell/命令/退出重登联合Guest验收仍待完成。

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
