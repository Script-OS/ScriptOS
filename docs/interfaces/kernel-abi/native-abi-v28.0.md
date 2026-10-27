# ScriptOS Native kernel ABI v28.0

本版硬切 Native revision28、ProcessSelf interface revision4 / operation-set `0x534f535052430004`。SDK、ELF notes、PM与formal路由使用同一revision。未改条款继承[Native v27.0](native-abi-v27.0.md)。当前仍缺完整Guest enrollment与M1验收。

## ProcessSelf ObserveNormalWorkspace

Blocking operation9，无inline words、descriptor或attachments。需要单独授予right bit4；旧默认ProcessSelf grant不自动获权。成功结果为`[normal_workspace_id, normal_workspace_generation, 0]`，generation为非零u32。

内核先联合检查当前ProcessSelf grant、Live StartFact与sealed caller，再刷新原protected B4 pair。SYSTEM返回peer，NORMAL返回local；本地实例必须匹配active boot generation及真实workspace generation。pair不可用或刷新丢失返回`WouldBlock`，不读取旧缓存。该结果仅为当前实例观察，不是session、admission或跨workspace能力。旧DescribeBootContext保留原BootRoot语义。

CoreInitialPlan仍为revision3 / 19words，word4的ProcessSelf rights允许Snapshot与显式CreateByteChannel、ObserveNormalWorkspace组合。Assembler从同一checked Source完整保留这些rights；MM及Kernel沿原plan校验。

## SourceSelection7与匿名Secret bulk

BootNativeSourceSelection改为v7 / `SOSBSRC7`。原80-byte NamedGrant行bytes44–47记录原machine Endpoint seed的provider root index；`u32::MAX`表示无此投影，Clock必须为无。该字段不提供路由或创建provider权力。

ordinary bulk上限为5行。原行byte62为backing kind：0为InitialImage（原member/offset）；1为CommittedAnonymous且member/offset必须为零；byte63为零。匿名供给只接受调用者原MM stream中唯一已committed的一页SystemSecret reservation；Acquire请求仍只有request-id与profile-key。MM和Kernel联合原Source/instance/client slot、真实Live provider、原MappingId及HS owner校验，不接受caller自报VA/ObjectRef。

InitialLayoutSeal仍为v7，只有InitialImage行进入原最多双window seal。匿名供给由原MemoryControl匿名journal保留并发布，未增加第二个owner或operation registry。

ConsumeOnAnyTerminal=3：请求通过真实Move交付，调用者source被消费；provider引用只在原Invocation作用域内可用，禁止Duplicate或转发。每个终局移除两侧投影，经原BulkRevoked/HS scrub/ACK推进generation，不恢复source。原Decommit/Release完成匿名页结算。ReturnOnAnyTerminal用于Entropy；成功归还后本地复制盐并擦整页，最后BufferClose先关闭latent provider投影，再Decommit/Release。

## 普通服务consumer

Credential固定八槽：Process0、Namespace1、Clock2、Raw3、MM4、Identity5、Random6、provider7。Identity保留六槽；Terminal增加MM5与Credential6。初始句柄generation为1。Identity interface v2在原两项恢复query后加入PrepareFirst3、CommitFirst4、ResolveOperation5；Prepare的Borrow预算为2，其余为1。Credential EnrollFirst只接一个Move RW Secret Buffer，预算1、深度0、Consume终局；成功只返回真实durable Active的UserId/CredentialGeneration。

公开descriptor经既有Ordinary页同步Snapshot后立即清零。密码、盐、verifier与KDF工作区在本地Secret存储；没有收到可撤销映射的Rust借用跨trap。原Identity/Credential Head CAS是持久提交边界；未知结果保留同一creation operation、invalidate本地历史并走原D90/Head恢复，不能以KDF完成代替enrollment成功。
