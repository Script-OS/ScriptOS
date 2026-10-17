# M1 implementation handoff

> 2026-10-17 当前代码交接见[Native20与动态执行handoff](../c5-native-application-launch/handoff-20261017.md)。M1仍未完成；下文2026-10-03的切片分解保留为总体实施顺序。

> 2026-10-03：架构与实施分解已完成，本轮未执行runtime。唯一进度账本仍是[plan §2](plan.md#2-任务状态和证据等级)，当前C5设计窗口的成果不是C5/C6/C7运行完成。语义权威见[M1组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)与[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。

## 1. 领取单位与交付规则

12个change、46个切片。一次领取一个切片，或同一owner下直接相邻且可验证的两片；不能用“实现M1”作为没有出口的任务。任务编号只用于计划，不新增runtime实体。`implementation-plan.md`保存未来步骤，`tasks.md`只投影当时执行窗口；设计清单全勾不满足这些change的实现归档门。

| Change | 切片 | 主要出口 |
|---|---|---|
| [A Audit](../c5-durable-audit-delivery/implementation-plan.md) | A1–A4 | 本地窗口→持久批次→压力循环→交互/关闭checkpoint |
| [B 两VM](../c5-normal-workspace-runtime/implementation-plan.md) | B1–B4 | 分阶段profile→一次性物化→本机typed通道→normal运行 |
| [BP 加载器](../c5-service-startup-blueprint/implementation-plan.md) | BP1–BP5 | 公共入口→配置持久→常驻执行→默认图→显式恢复 |
| [C 流/终端](../c5-stream-terminal-foundation/implementation-plan.md) | C1–C4 | ByteChannel→UART→trusted Terminal→normal session |
| [D 真实用户](../c5-trusted-user-activation/implementation-plan.md) | D1–D4 | 秘密/KDF→首用户提交→认证/admission→typed激活 |
| [E VFS/env](../c5-workspace-vfs-environment/implementation-plan.md) | E1–E4 | CoW/接口→文件持久→env→容量与引用 |
| [F 普通启动](../c5-native-application-launch/implementation-plan.md) | F1–F5 | 共同合同→SYSTEM consumer→User consumer→包/装配更新→多member/内存 |
| [G shell](../c5-native-shell-experience/implementation-plan.md) | G1–G3 | 普通shell→公开命令→并发pipeline |
| [H 持久分支](../c5-workspace-revision-projection/implementation-plan.md) | H1–H4 | 目录/operation→snapshot/fork→干净选择/rollback→共享与恢复 |
| [I 电源](../c5-orderly-shutdown/implementation-plan.md) | I1–I3 | 授权及关准入→数据/业务审计关闭→唯一HS reset |
| [J C6](../c6-m1-cutover-rehearsal/implementation-plan.md) | J1–J3 | 完整证据→资源/故障矩阵→删除清单与Git回退排练 |
| [K C7](../c7-m1-production-cutover/implementation-plan.md) | K1–K3 | 一次正式切换→默认入口复验→M1证据收口 |

H-R物理回收不计入上述M1切片；其独立proposal保留，不能借E/H打开。

## 2. 实施顺序与可并行边界

跨change的依赖以切片交付物为准。`B依赖BP`与`BP依赖B`不意味着整包相互等待；前者可能只消费SYSTEM已运行的loader，后者的最终联验才消费normal。下列顺序明确这些不同出口。

| 批次 | 可以领取 | 必须先得到什么 | 这一批不声称完成什么 |
|---|---|---|---|
| 0：规格与纯机制 | A1、B1、C1；E1/F1/BP1/H1/I1的codec部分；D1秘密合同 | D139和对应已有审计债务的合同/修复；共享ABI注册由一名owner串行分配 | 无guest、无资源实测，不启动普通User |
| 1：SYSTEM首个普通服务 | B2→F2→BP3的SYSTEM本地部分；BP2初始选择与A2 | B1/F1/BP1/BP2规格；SYSTEM seed真实Ready | 不等待normal、User、VFS或完整BP4；初始配置由受信host provisioning提供 |
| 2：本机与无用户支持 | B3→B4；C2→C3；E2/E3；A2/A3；D1实际KDF与服务恢复 | SYSTEM F2/BP3可运行；normal支持在B4后接线；各codec先完成 | 服务Ready不等于有真实用户；只SYSTEM ready不能冒充交互门 |
| 3：真实激活与首shell | C4/A4，D2→D3；BP4全部必需目标；D4、F3与G1最小consumer同批实现和联合验收 | normal支持Ready、两侧Audit cut、trusted seat、真实用户提交和admission；C4/F1/F2/E2/E3机制接口及D3 admission出口具备 | 同一真实shell完成认证登录、命令、exit/relogin；首shell可用初始包，不要求先完成用户包安装 |
| 4：日常应用 | F4→F5；G2→G3；E4 | G1/D4/F3同一真实shell联合验收、真实用户single-member闭包、VFS/env/stream | 不用普通shell完成来代签fork或关机 |
| 5：持久管理与电源 | H2→H3→H4；I1/I2的机制可与H并行，I3需其管理operation能settle；BP5恢复 | E/F持久owner、用户命令入口、A4 checkpoint/关闭语义 | 物理GC、clone、新用户创建、多VM切换仍不在范围 |
| 6：完整验收和切换 | J1→J2→J3→K1→K2→K3 | A–I/BP所有M1 consumer出口，审计债务门关闭 | M1不是umbrella FINAL-2完成 |

B1/F1涉及共享启动类型与授权合同，不能两个agent各分一套tag/字段。B3跨kernel通道先定codec/状态，再分别接两端；未完成另一端时用host模型证明局部不变量，不能注入假peer冒充guest闭包。A的本地持久机制不等待B runtime；normal经SYSTEM raw的预算验收在B3/B4后追加。D1的codec可先行，实际secret采集测试在C3后；C3只消费D1合同，不等待整个D1 guest出口。

依赖图只表示主要机制出口，完整接受条件见各slice表：

```mermaid
flowchart TD
    B1[分阶段profile] --> B2[SYSTEM seed]
    F1[普通launch合同] --> F2[SYSTEM普通launch]
    B2 --> F2
    BP2[初始配置与选择] --> BP3[SYSTEM loader]
    F2 --> BP3
    B3[本机通道] --> B4[normal基础与assembler]
    BP3 --> B4
    B4 --> E[VFS与Env]
    F2 --> C[UART与Terminal]
    A[本地Audit持久与压力] --> A4[两侧启动checkpoint]
    B4 --> A4
    C --> D[enroll与认证admission]
    B4 --> D
    E --> U[D4/F3/G1同一真实User shell]
    A4 --> U
    D --> U
    U --> G[G2/G3日常应用]
    G --> H[fork与干净rollback]
    G --> I[关闭与reset]
    H --> J[C6]
    I --> J
    J --> K[C7正式切换]
```

## 3. 首个规格切片必须交付的内容

无需再请求业务取舍确认。实现agent应在唯一`docs/interfaces`规格与shared codec中完成以下明确工作，再接provider/consumer；这不是允许各模块自定协议。

- 先查当前类型/接口/op注册与D129，分配无冲突revision/tag/op并明确hard cut。请求/响应固定字段顺序、LE宽度、长度前缀、对齐、reserved-zero、可变区/附件界限，不能直接序列化Rust内存布局。
- 每个操作列handle类型/rights/调用主体与scope、可否Move/Borrow、可信context来源；构造、观察、停止、释放分别说明生命周期。不从payload UserId、PID、VA或role名字推权。
- 对照本slice提交点列Prepared/Committed/Unknown/Terminal的原owner事实及可查询operation；区分拒绝且零效果、已部分提交、回复丢失。使用原有错误模型承载错误；需要新值时在同一codec分配，不随意字符串化。
- 明确每个有限集合的上限、超限拒绝点、counter回绕和预算来源，给canonical/畸形/越界/错代/重复向量。数字由既有ABI限制与所需consumer推导，不凭旧C4容量照抄新拓扑。
- 同一切片提交文档、codec、provider与consumer所需注册变更，编译期不可达的新功能仍不能绕过权限。旧格式不得在production额外保留兼容解释。

M1中已经选定的存储粒度（4KiB节点/修改单元、256-byte inline、64KiB extent）是格式输入；栈深、驻留页、最小RAM、IO/审计净额度是待测输出。两者不能混写成“预算已通过”。

## 4. 资源与故障验收表

| 范围 | 所属切片 | 必须产出的实际证据 |
|---|---|---|
| boot source和seed | B1/B2/B4 | 每VM ELF/签名条目、source lease存续、已准备未启动页、handoff前后唯一owner、失败回收；MM Ready后零materializer重入 |
| 新服务及普通应用 | F2/F5及各服务slice | 真实ELF bootstrap/runtime调用图、guard/W^X/栈/heap；不能把历史C4数值直接加总当当前证据 |
| 本机通道 | B3/B4 | 队列/对象/in-flight/完成与取消reserve、Wired页、Move escrow/peer death终局、两侧Audit扣账 |
| Audit | A3/A4 | 启动到sink前未持久窗口上限、持续批次净退款、两侧维护reserve；高水位可终结/可落盘，满盘暂停；最终尾部允许丢失 |
| 持久树/分支 | E4/H4 | raw header/内容/索引/事务实际占用，初值共享、局部改写、fork深度与读成本、保留与满盘；逻辑删除不伪退款 |
| 关闭 | I2/I3 | 每owner最后所需provider、业务cut固定点、raw Close/flush收据消费、transport保留到结束、真实HS SRST |
| 资源自适应 | J2 | D121同构建matrix、真实minimum与明确拒绝，enabled/online/schedulable集合和全机frame/commitment账守恒 |

未知提交结果、超时、进程死亡不能统一映射为“无效果”。恢复检查真实持久owner Head/operation，D90检查实际对象/mapping/设备关闭；不得用测试driver代写状态。M1允许明确失败/停机诊断，没有持续进展保证的故障不必为它新增通用恢复框架。

## 5. D111验收编号与证据输出

这些编号用于J/K的harness与报告，不改变D111原范围。每项保留正向、最关键拒绝、故障/恢复及对应输入身份；未执行不得填PASS。

| ID | D111项 | 必需consumer/证据 |
|---|---:|---|
| M1-01 | 1 formal微内核 | B/F的真实用户trap/IPC/wait/Start/D90；K唯一production ABI与旧旁路归零 |
| M1-02 | 2 内存 | B/F的4KiB、ordinary heap/stack、guard/W^X、fault与回收，不提前复用 |
| M1-03 | 3 启动 | B/BP的signed source、PM-first、OSReady/seed/loader顺序与配置替换；无QEMU loader authority |
| M1-04 | 4 登录 | C/D真实secret/enroll/verify/admission/rotate/disable/revoke，T6重新认证 |
| M1-05 | 5 包/装配 | F的staging/Promote/Head/Action与旧revision pin；E的/bin/app/deps只读投影 |
| M1-06 | 6 Native | F的SDK clean build、真实multi-member direct调用/两个版本及relocation拒绝 |
| M1-07 | 7 VFS/容量 | E/G文件操作/cwd/symlink/data/safe及授权容量，满盘明确拒写 |
| M1-08 | 8 env/stdio/terminal | C/E/G不可变EnvBlock、single input consumer、真实有界并发pipe |
| M1-09 | 9 应用 | D/F/G普通shell/coreutils、Completion/异常/exit回登录、部分Start清理 |
| M1-10 | 10 持久与电源 | H/I同盘snapshot/fork/rollback、干净重登、选定业务审计+数据关闭、真实reset；凭据不回滚 |
| M1-11 | 11 资源 | J2同一build资源矩阵、每enabled hart实际normal负载、账本集合守恒 |
| M1-12 | 12 熵/验证 | D/J无熵拒secure新操作、真实熵消费者与同盘恢复；K production无test-mode/旧路径 |

每个slice结束采用同一证据条目：`slice id / 输入Git与工件身份 / 修改文件 / 权威及wire revision / consumer / 命令与exit / 正反结果 / 原日志与可复现工件 / 已知限制 / 后续consumer`。J3的C6 SHA、删除清单hash和K2最终SHA只有实际完成时填写。C6/C7不能靠当前文档提供未来hash。

## 6. 开工和退出

本表的2026-10-03设计交接没有执行Rust/QEMU、发布新generation或删除旧runtime。当前用户已授权先修审计项再贯通登录和应用；2026-10-05 A1有限实施及C1局部机制host复审状态见plan §2与原change tasks。继续按上表推进C1生产接线、A2–A4、B1/B2及普通启动等前置，不再重开D1–D5业务讨论；范围改变或新权限需求才回到架构裁决。

Rust编译使用任务独占target，先保全日志/必要工件后清理自己的残留，不删除其他agent资源。验证纪律和真实构建入口分别见[testing](../../dev/testing.md)、[build-and-toolchain](../../dev/build-and-toolchain.md)；各新的harness/CLI路径都是待交付文件，不能在报告中当成已经可运行的命令。
