# Rootless D90 执行测试

2026-10-17，在`766ff730`交接点补齐原Life WIP的执行证据。本片只修改
`lifecycle_ordinary_transfer_tests.rs`与实施记录；Runtime动态调度/current/Exit、
完整Native20 producer、Guest及F1/F2/M1仍开放。

## 原owner与验证范围

复用同一genuine World的真实MM/control、assembler、LA、Prepared AS实际IPC Move、
typed Permit移交与StartCommit。child使用实际ThreadKey；同一WaitCore的thread容量
从2对齐World的32，未改变生产容量，也未取模或重铸线程身份。

8个新场景直接调用`prepare_ordinary_dynamic_d90_into`、
`revalidate_ordinary_dynamic_d90`和`commit_prevalidated_ordinary_dynamic_d90_in_place`。
它们没有新增BootRoot row、owner、registry或cleanup journal。

| 场景 | 实际执行和断言 |
| --- | --- |
| Admission | 未绑定真实Thread拒绝；错误seal、StartFailed拒绝；真实child表的SourceReserved无coverage时fresh prepare拒绝，prepare后新增reservation的revalidate也拒绝。进程/线程/AS/Fault保持Live/Ready/Live/Published，表快照和reservation保留。 |
| NoEndpoints | 原AS-owned child实际freeze，再走原D130和最终回收。 |
| Providers | child真实表持两个已发布Endpoint；另一个真实World线程的同一WaitId等待两source。prepare/revalidate无效果；commit使两个provider Closing、销毁两source，仅返回一个wake，结果ProviderDead且只能取一次。 |
| Sticky IPC | 原create_unpublished与child表issue/last-reference Close使Endpoint消失；原require_ipc_reclaim义务保留。无Endpoint不等于已经取得IPC receipt。 |
| AlreadyClosing | 实际begin_provider_death后，fresh composite拒绝，Life/Fault不freeze；沿原Endpoint收尾后才重新prepare。 |
| Drift | prepare后原provider状态变化、真实child wait注册变化均拒绝旧token；原wait结果仍WouldBlock，取消该wait后才重新prepare。 |
| MM death/LA revoke | 实际Permit observation Close、LA撤销及原MM D90后，child仍依原AS-owned lease完成自己的rootless D90。 |
| Kernel fault | 原Kernel actor、Fault cause、status23随同一composite进入真实TerminationFact与回收。 |

每个成功场景都核对实际Process、Thread、AS、Fault被冻结。后继prepare/revalidate拒绝
已退出child，不再制造第二个live transaction，原TerminationFact保持不变。

后半段继续使用同一EndpointArena和WaitCore：原D130拆映射、原五页backing的
Release/ACK之后，有IPC义务的finalizer仍拒绝；原`reclaim_provider_ipc_step`取得真实
receipt后才放行。completed IPC重放零重复效果。随后原published D90 finalizer、MC
closure/retirement、completion ACK完成，原pool/leaf容量恢复，Process同槽generation+1。

该夹具的HS backing仍由原有限FakeHS adapter提供；不证明HS执行或机器policy准入。
SourceReserved负控只通过真实表API保留尚未交给begin_source/HS的reservation，producer
key来自实际Active MM；不mint Source owner或coverage。拒绝后原token取消，不声称
覆盖Source成功birth、Source MM-death coverage或物理Source清理。

## 完整Host执行

使用本机`cargo/rustc +stable 1.98.1`、`--offline --locked`，
`RUST_MIN_STACK=33554432`、`CARGO_INCREMENTAL=0`、`CARGO_BUILD_JOBS=2`、
`CARGO_PROFILE_TEST_DEBUG=0`。唯一缓存为`target/m1-f2-host`。

```text
cargo +stable test -p sos-kernel --lib --features formal-m1 --offline --locked \
  --message-format=json-render-diagnostics -- --test-threads=2
```

`host-v4`实际RC0，1532passed/0failed/5原ignored/0filtered，8个新增case全部ok；
编译及执行合计30.54秒，harness执行9.81秒。全部16个原transfer测试函数保留。
600项公开构建输入在运行前后稳定，除该测试文件外599项与交接点完全相等。

本机记录根为`target/evidence/m1-20261017/rootless-d90-tests-v1/`：

| 记录 | 字节与SHA256 |
| --- | --- |
| `host-v4/receipt.json` | 771 B / `28b8f1405901db190433cea6f023a78c17a8c510d71628f602de3daecc296d5a` |
| `host-v4/request.json` | SHA256 `14fab7a0225f6b2d871be62e9961536ab6d236f5568bd21c2d559b4010f7a524` |
| `host-v4/stdout.log` | 204313 B / `bccb88d9c1367f835ada526f746cb9eeafebff0e265d8127aec5c0d098e4db4a` |
| 实际Host test executable | 65353312 B / `f167b6b311542103d01f455e5cd668c09b973b8d55837742f6270fb2cb2db507`，Cargo fresh=false |
| 最终测试源码 | 132850 B / `2f27995e6aa158253a827469e2323f83e21e74685335dd1942aed78aac9996df` |

这些文件保留在本机，不将target、缓存或私钥纳入Git。独立review另沿原四份账本登记。
验收后保留49份dep-info与成功/失败的实际测试程序，仅删除本轮新建的Cargo target，
移除前allocated为160899072 B；记录为`cache-cleanup-v1/receipt.json`。

## 失败历史

- `host-v1`：离线缺锁定fatfs git checkout，resolver RC101，未编译/执行测试。随后
  `cargo fetch --locked --target aarch64-apple-darwin`补齐缓存，Cargo.lock摘要未变。
- `host-v2`：测试夹具遗漏两个prepared/outcome的32线程泛型及WaitObjectAccess导入，
  RC101且没有test executable。
- `host-v3`：完整1537项实际执行，1524pass/8新增fail/5原ignored/0filtered。新增断言
  误写重复live admission及fresh SourceReserved的错误码；原Published Endpoint仍持
  publication引用，不能把provider handle Close当成Endpoint消失。仅修正测试预期与
  Sticky夹具构造，未放宽产品检查。失败日志、源码冻结与实际失败executable均保留。

下一步按[handoff](../handoff-20261017.md#接手顺序与架构控制点)接Runtime的实际
MC/MM provenance、scheduler/current/dispatcher和rootless终端栈；本片不签这些门。
