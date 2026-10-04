# M1 运行组成与实施交接收敛（D139）

> 状态：2026-10-03，依据用户“其他按建议”和“继续补齐架构与OpenSpec”的授权完成工程选择；不是运行实现完成记录。
> 权威正文：[M1运行组成](../architecture/lifecycle/m1-runtime-composition.md)。业务范围保持D132–D138。

## 决策与理由

1. 每VM基础OS仅PM/MM/Audit。其后固定workspace就绪步骤准备存储/包和唯一assembler，最后由assembler普通launch所选loader；loader再编排上层服务。借此消除配置/Package/assembler启动环，基础OSReady不等待登录。
2. 复用boot bundle/一次性materializer/预封permit，为固定WorkspaceSeed提前准备但延后执行。明确区分Foundation与WorkspaceSeed，seed不承袭所有基础root的健康语义；MM接管后无新的物化入口。SYSTEM seed为block/rng/raw/Entropy/Package/assembler，normal仅assembler。loader、Identity/Credential、Terminal/UART、VFS/Env为普通服务。
3. 各VM一个assembler终身单writer；SYSTEM提供normal只读初始输入，不接管其运行Head。M1不做双assembler或BootRoleLease热交接。默认登录控制复用Terminal的逻辑模块，loader不处理秘密，Terminal发布真实交互门。
4. 配置由各assembler持久管理，raw/Package先就绪，再将选定config的受限RO view交给loader；编辑只改下次选择。last-usable与exact工件一起保留，坏图不自动回退。M1坏登录图的恢复使用受信host离线provisioning入口，不增加guest免认证恢复shell。
5. 本机通道采用两侧kernel局部引用、HiveBase绑定的Wired有界传输及有限typed导出，不新增gateway daemon。Buffer先copy，Move/Borrow和secret清理语义保持；未知结果不盲目重发。
6. Audit选一次一批的闭合创建前缀，复用stream内有限状态核seal/ack/额度，可信Audit核raw持久结果；不加kernel批次密码学证明或公开receipt对象。触发checkpoint先返回接受，避免等待自己的Terminal造成环。
7. SecretBuffer跨服务统一Move给Credential，KDF内部才借用映射。normal VFS/Env持各自域，M1路径复制B+树/extent/短内容内联，写成功以持久Head为准；静止snapshot/fork及串行恢复沿原owner完成，物理回收后置。
8. shell固定小语法和真实pipeline；关机按所需服务活性安排停止依赖，不机械逆启动图。所有实现以真实consumer和现有权限/生命周期机制交付。

## 明确修订的旧假设

D114/D115只给基础root预物化的旧限制扩展为本代已签的有限WorkspaceSeed，除此之外普通启动仍由assembler；不是运行中重开kernel loader。D125/C4全root roster转为分阶段profile，不保留兼容分支。D128交互控制部署固定于默认Terminal模块，认证/admission顺序不变。旧§2.25.3 SecretBuffer Borrow入口改为Move。D116的SYSTEM Environment在normal实例本地运行，SYSTEM指执行身份，不是全机单实例。

仅新增必要的阶段分类和各已有owner内状态，不增加常驻bootstrap、配置、日志或通用事务服务。具体opcode/LE布局/栈页预算在每个change首个规格切片固定；这些属于实施交付，不重新开启已定业务范围讨论。

## 验收与限制

架构与实施计划可以交接，不代表C5 runtime或M1完成。现有C4证据继续有效；首个seed/普通SYSTEM启动、本机调用、真实登录、持续Audit、fork恢复和关机必须获得新的guest证据。资源限额以真实工件核算，超出能力明确拒绝；不承诺任意负载或所有故障下进展。

## 默认loader实现来源补充

2026-10-03用户先提出考虑直接复用zinit，随后明确架构契合与净复杂度优先，需要大规模改造时仅参考。根据已核对的宿主进程/Tokio/信号/关机耦合，当前选择以设计参考为主；不把整体移植或验证移植作为BP1/BP3前置。局部源码只有在独立、适配小且能减少实现/维护成本时才引入。此项不改变PM与loader分层、typed权限、失败停止或下次启动替换保证。见[权威组成](../architecture/lifecycle/m1-runtime-composition.md#31-默认loader的复用路线)与[具体评估](../../openspec/changes/c5-service-startup-blueprint/zinit-reuse.md)。没有引入源码或完成目标构建。
