# SystemMemory 跨操作请求身份审计（2026-10-03）

基线 `4e3a66f2c0854a0e429d8b3a39e296ee884228a3`，源码位置按该基线。承接[普通MM请求](20261003-mm-system-runtime.md)与[匿名journal](20261003-anonymous-operation.md)，按SystemMemory v1、tasks 5.1/5.2/5.8补查请求身份边界。确认 **[P2] Pinned DMA绕过MM共用请求受理状态**，已[独立立项](../../mm-pinned-dma-request-identity/proposal.md)，PROPOSED、未实施。

| ID | task/spec不变量 | 当前实现、证据与边界 |
|---|---|---|
| I01 | Process/request完整key与单调新请求 | Memory Service SystemMemory v1明确Reserve及AcquirePinnedDmaWindow均为当前exact Process generation内严格单调request；完整幂等key不含独立operation序号域。现有driver连续使用1/2，与该解释一致。 |
| I02 | authorized caller不是request已受理 | `mm_registry.rs:653–691`核Active/direct envelope/完整root及operation子集；它刻意先于payload decode，不能在这里只凭允许Acquire就证明request未消费。原三项gate tests通过。 |
| I03 | canonical decode保留原request字段 | `memory_service.rs:368`核shape、nonzero id、typed operation/profile；decode没有访问MM高水位。新观察使用原canonical decoder，id1/2/3均合法。零id仍由原typed构造/decoder拒绝，本轮未新增零id执行。 |
| I04 | device新受理与等值生命周期 | `mm_registry.rs:801–944`同request先核purpose/spec，未知key核high-water，再选址计费/提交；Release沿原key与tombstone。原module相应atomic/replay fixtures通过。 |
| I05 | bulk也参加原MM序号 | `:948–1124`按requester/request恢复，并核原owner high-water。另一个已确认的每profile单次发布缺口沿原提案处理，本项只处理跨operation request身份，不重复修正。 |
| I06 | 匿名使用原root序号与独立kernel operation | `mm_registry_anonymous.rs:357–505,531–682`读写同一layout request high-water；request与kernel layout operation不是同一个编号。其退休/ACK/退款已由既有142项审计持有，本轮未重跑该全套。 |
| I07 | **[P2] DMA target缺请求状态** | `driver_dma_window_target:695–713`只有`&self, caller`；不接request/profile，也不读写高水位。device request=2提交后，规范化DMA1/2/3均通过原authorize/decode/target，water保持2。观察只证明这段MM路径。 |
| I08 | **生产adapter也没有受理提交点** | `memory-manager.rs:656–699`使用不可变registry，解析target后直接构造op5 descriptor，成功只返Buffer/GVA/length。结合dispatch`:330`没有后置状态写入，fresh成功也无法推进MM高水位；该Native body仅静态核对。 |
| I09 | kernel单profile恢复与跨operation身份分开 | `memory_control.rs:1449–1717`、`objects.rs:160`用原pin plan/receipt找source，核exact profile/backing/唯一handle/grant。原三根fixture在device id1之后用DMA id1发布，改DMA为2则被pin身份漂移拒绝；没有跨MM operation历史输入。fixture不执行MM binary。 |
| I10 | 当前正式consumer遵循连续序号 | `block-driver.rs:161–201`、`rng-driver.rs:156–196`用Reserve1/Acquire2。当前缺口不直接证明正常启动失败、第二次pin、grant续期或权限扩张；错误输入应由provider结构化拒绝。 |
| I11 | 实际执行与错误现状分开 | 01 module12、02 kernel exact1，共13项唯一既有host tests通过；03新观察编译失败未选测试；04实际执行1项观察、包含3个case。派生marker更正和全部原日志保留；不计为16项或14项正确性测试。 |
| I12 | 本轮界限与下一段审计 | scoped Atlas首个function过滤未命中method，后续exact search确认方法，物理源码优先；结果不证明全仓absence。普通D90 completion/reuse、动态DMA、完整MM-2/DEV-1及C5登录/shell/`/app`/`/deps`继续独立审查。 |

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/mm-request-identity-20261003/README.md)保存4条命令的argv/cwd/UTC/env/RC和原stdout/stderr、两版test-only补丁及物理声明。新观察复用上一轮保留工作树：其production source与本轮Git基线一致，旧bulk观察仍编译但全部过滤，只有namespace目标被执行。初版缺类型限定的编译失败不算测试；04摘要marker解析更正不改raw字节。

本轮只新增审计/提案/证据及两处索引；不改Rust、manifest/lock、预算或权威正文。并行M1架构文档保留并排除提交。两个本轮专属Cargo target按预检确定的确切路径清理，结果以cleanup为准；工作树延续原pinned保护继续保留。C4出口及C5 apply状态不由本轮改变。
