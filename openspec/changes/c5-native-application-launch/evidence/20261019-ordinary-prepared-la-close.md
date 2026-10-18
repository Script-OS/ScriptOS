# Ordinary Prepared LA Close：剩余执行验收

`ORDINARY-PREPARED-LA-CLOSE-01`，基底 `70ebc6877f19e2a6bfe094e33b3d70e0b759b456`。产品此前已把LA Close延后到PM Invocation已知Closed且status为Started/TargetFailed之后；本片只补执行证据，不修改产品、ABI、fixture、consumer或预算。

## 两层实际执行

Services新增 `ordinary_pm_continuation_retains_la_until_known_closed_terminal_and_exact_close`，十五个场景实际调用原 `start_through_pm_with`、`finish_pm_start_invocation_with`、终态/status gate与允许终态的LA Close helper。checked RuntimeAssemblyOwner是真实原方法；已取得StartPrepare pair、MM Source Move和Kernel/PM结果是Host输入。

原72B descriptor始终携同一StartPermit Move；每次仅一次Endpoint Start。成功后先retain exact Invocation，再Close descriptor。Start未知/非规范成功不能认证Invocation，保原pair/owner与failure/D90边界，不捏造Invocation或重发Start；descriptor Close未知但已取得规范Invocation时保Waiting。Wait deadline/unknown保持Waiting，TakeResult unknown/非规范成功保持Terminal；malformed业务reply为Closed(None)，InvalidRequest/NotAuthorized也不授权LA释放。

Invocation Close未知时已保存ResultTaken(Some(Started))。重入只发同一Invocation Close一次，不重复Wait、TakeResult或Start；第二次success由Host execute输入，仅证明continuation形状，不证明第一次Kernel Close已提交而丢回复后的真实Kernel重放幂等，也不称原bin自动重试。LA Close未知或规范拒绝时保原creator key/LA/RuntimeLaunch，成功才ordinary_closed移除本operation。

Kernel扩原genuine helper的两个owned-attempt路径，不增枚举或持久状态。原真实MM Prepared pair生成后、typed IPC Move前，实际 `close_local_system_launch_authority` 对同LA返回OperationDenied，table/child usage/SystemIssuer usage保持，MC lease仍AS-owned。原真实Consumed+StartFact replay和原FailurePending→typed Term分别执行后，同LA typed Close成功，local observation失效，真实Live StartFact或StartFailed Term不变。

原physical回收tail与完整旧断言保留并执行；复用该helper的旧target-capability失败/slot复用方法也在完整门中通过。这个World的IPC provider是MM实际actor的Host typed机制，未认证生产PM profile；Kernel真实permit消费/Term与Services规范业务reply输入分层，不能拼成PM binary与Kernel联跑。

原bin source仍在finish成功及Closed(Some(Started/TargetFailed)) gate之后才调用LA Close。上一片同次v14已有PM362实际Started、Assembler369同LA MetaClose成功，作为既有分层正向佐证；ReadReply只观察成功与48B长度，未读业务payload，本轮无新Guest读取/执行，原诊断仍FAIL。

## 最终门与工具遗漏

静止 `candidate-v1` 的714份源码只比173最终版改两个cfg(test)文件，其他712逐字保持。四完整request714精等本片freeze且执行期间稳定：

| 完整 profile | 通过 | 原忽略 |
| --- | ---: | ---: |
| Services M1+C4+package lib及原两个bin | 467（两个bin各0） | 1 |
| Services C4+package lib | 467 | 1 |
| Kernel default lib | 1196 | 4 |
| Kernel formal-m1 lib | 1585 | 5 |

全部0失败、0过滤，保存6份实际binary及相邻`.d`、request/receipt/完整日志和rosters。旧名称/status/ignore reason/多重性保留，旧should-panic属性未改；Services恰增1方法，Kernel无增删。Services十五case与两个Kernel原方法的有效exact运行分别实际1P。新增transfer断言由formal/C4配置编译执行，default配置不包含该module；default request中的714是外层冻结清单，不是其实际编译依赖全表。

首次Kernel exact误用模块路径`transfer_tests`，实际0测试行，只完成编译，未当作执行PASS。原request/receipt/日志/binary保留；新runner-v2增加exact目标成功row必须恰1的门，修正完整模块路径后的Consumed/FailurePending各实际1P。未改旧回执、未改产品或测试期望来迁就遗漏。

相对173只有本片两文件不同；相对argv v4/B2来源链累计三份测试文件变化：Services ordinary测试、Kernel creator测试与transfer测试。完整cfg(test) include链与原B2实际18份`.d`均核三条path不参与生产依赖，旧四公开ELF/.d实际pins沿173 root重核记录关联。没有把其他712都说成等B2；没有新Native13/linked/SYSTEM9/Guest/SourceCaller执行或新成本测量，不把未构建写成成本为零。

## 有限结论和磁盘

只关闭第174 finite child，保原Kernel关闭规则。未知StartPrepare完整custody协议、required ProcessSelf/Namespace、typed business Ready、第7 provider159/owner-client/bulk/Device、Assembler持久consume/typedClose/日志行回收、fulljournal/Unhealthy、父7/8/F2/DYNAMIC/M1仍开放。不改EntryContract或consumer绕过required能力，不新增authority、owner表或标识映射。

173/174完整门结束后，逐目录lsof确认无open fd，清理两份root自有Cargo cache共316079501逻辑字节（约301MiB），其中registry/git符号链接只解除，不跟随目标。实际binary/.d/日志/receipt、用户Cargo/rustup与所有opaque输入保留。本片无opaque Source/raw/key/private handoff读取或hash。

## 原件索引

根目录 `target/evidence/m1-20261019/ordinary-prepared-la-close-v1/`：

| 原件 | bytes | SHA256 |
| --- | ---: | --- |
| `contract-draft-v1.md` | 4384 | `f50c4eec65c69b18376030efa80e8edd5c7a570f8b2e6f5eab1b5d4faa528d50` |
| `candidate-v1/freeze.json` | 118311 | `b251317a8eed847207e16563ecf6b16b8a8dd91f09cced82f53b3b32c5ece68b` |
| `candidate-v1/patch.diff` | 16171 | `b8b517dadb158b3e656cef1cfdc7bf9c0064eb5409fac983c609de2e3f9b67d6` |
| `final-host-audit-v1.json` | 4910 | `55c9531fd04163836a3714c4a862818b0acec96067d5066551907d3c5d2ff795` |
| `services-m1-full-v1/receipt.json` | 2587 | `85c4a835013e45add934aa99031ade55ae2029a9739a1884979b1bde99ccb586` |
| `services-c4-full-v1/receipt.json` | 1305 | `e7580a41fc9cf99a394221c1deb8bc1700b955ef178f781ee505eac71acfb7db` |
| `kernel-default-full-v1/receipt.json` | 1281 | `1cc1aa5654f6c263352436b5c5973d9928423ef154831f3ea223259a6796da29` |
| `kernel-formal-full-v1/receipt.json` | 1282 | `d13c73e9fc7b7b0d33cd9f6af30e3919e015df3b152183eca71935cac7572ca2` |
| `ended-owned-cargo-cleanup-v1.json` | 1512 | `e6562a25e73426047e1477bffe93504d803ac413af03d1fe28198df75d7af196` |
