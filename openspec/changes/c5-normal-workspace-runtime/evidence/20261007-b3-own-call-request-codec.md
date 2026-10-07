# B3 首个 OwnCall request codec 与原 Invocation 观察

日期：2026-10-07。输入 Git：`11fe6f477a3adff65914c8a8b56fb6b9afef7ad7`。规格：[local-workspace-channel v1.0](../../../../docs/interfaces/kernel-abi/local-workspace-channel-v1.0.md)。本片关闭原 B3 的请求字节/只读事实子项，完整 B3/B4 保持开放。

## 改动与消费者

`shared::local_workspace_channel` 固定384B header和canonical变长payload。绑定machine epoch、channel generation、request sequence、export id/generation、两workspace id/generation及两kernel revision/本地BootGenerationId。Source identity沿原56B ReceivedCallerIdentity；CallId、AuditTrace、grant digest、四维budget和deadline保持source namespace。两端身份是数据，decode与exact tuple比较均不产生权限、扣账、去重或终局。

首批只覆盖原Package Catalog两个operation和原Assembler RawStore op1..9。typed操作决定单个Ordinary RW Borrow的copy方向/范围，copy最大64KiB；最大WriteObjectChunk帧65952B。最多2 inline/13 descriptor words。Buffer source offset checked加法后仅在wire归零，原offset单独交回本地caller；wire没有RawHandle、Endpoint/ReplyHandle或GVA字段。Input需exact bytes；Output不携带请求Buffer旧内容。

原 `InvocationAuthority::local_workspace_request_snapshot` 从exact Pending Invocation读取原 immutable context/request/live audit binding。它拒绝Send、delegation、terminal和stale object，返回观察及source offset，不改变原 request、reference count、audit occupancy或预算/custody。binding和input仍由未来保护的channel commit核准；此方法不确认export、实际Borrow mode/rights/class，也不执行Buffer copy。

`package_request`/`raw_request` 核receiver-local envelope的origin、OwnCall模式、接口和words/count后消费原typed业务decoder。Original operation_id/ObjectId/RefKey/catalog offset规则保留。Shared测试中的Buffer只是合法编码的数据样本，不是HandleTable mint/custody证据；kernel测试创建本内核原Invocation并消费原envelope helper，也不是两VM RPC。

## 执行与输入保全

证据目录：`/tmp/scriptos-b3-request-wire-evidence-20261007`。四个开发阶段和一个最终单因素control均冻结663份repo/build/doc输入；每个Cargo执行的`*-inputs.json`和`*-receipt.json`核before/after全等。snapshot不含target，每阶段只在目录内hardlink未变化的文件。实际Cargo JSON、stdout/stderr、原host二进制、RV64 rlib/rmeta、toolchain和raw dep-info均保全。

工具链：pinned `nightly-2026-07-20`，rustc1.99.0-nightly `9f36de775`；stable rustfmt1.9.0。独占target：`/tmp/scriptos-b3-request-wire-target-20261007`；offline、incremental=0、jobs=2、host RUST_MIN_STACK=33554432。命令原argv/env/cwd/rc均在回执中。

| 阶段/命令要点 | 实际结果 | 范围 |
|---|---|---|
| v1 `cargo test -p shared --lib … local_workspace_channel::tests::` | RC101 / E0308 | 新test误把13-word array直接放入原16-word ABI；编译错误保全，不算产品red |
| v2 同codec filter | 11 pass / 0，RC0 | 首轮canonical/typed-data controls |
| v2 `cargo test -p sos-kernel --lib --features formal-m1 … local_workspace_snapshot_` | 1 pass / 1 fail，RC101 | 新terminal fixture未先publish_dispatched，被原expire门OperationDenied拒绝；只补原dispatch，不放宽生产门 |
| v3 `cargo test -p shared --lib …` | 257 pass / 1 fail，RC101 | 新负向误断言原Raw decoder接受op_id0；实际scalar_shape已经拒绝，修正错误断言并去掉重复canonical检查 |
| v3 M1 kernel全量 | 1196 pass / 0 / 4 ignored，RC0 | 中间输入，不作为final-v4替代 |
| **v4 shared全量** | **258 pass / 0，RC0** | 含13项新codec控制 |
| **v4 M1 kernel全量** | **1196 pass / 0 / 4 ignored，RC0** | 含2项新原Invocation控制 |
| **v4 default kernel全量** | **1080 pass / 0 / 4 ignored，RC0** | 同最终输入 |
| **v4 custom RV64 formal-m1 release lib** | **RC0，kernel artifact fresh=false** | `targets/scriptos-rv64.json`、build-std core/compiler_builtins、compiler-builtins-mem；RUSTFLAGS沿原Native recipe |
| causal-pending-v4 exact新snapshot test | **0 pass / 1 fail，RC101** | 只移除新snapshot的Pending谓词；原terminal调用实际返回Ok，最终同test拒绝。新机制因果控制，不是旧产品回归 |

最终RV64命令包含`-Zjson-target-spec -Zbuild-std=core,compiler_builtins -Zbuild-std-features=compiler-builtins-mem`；RUSTFLAGS为`-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no`。这是原JSON target的实际库构建，不是Native entry/guest执行或Wired栈闭包验收。

13 codec controls覆盖Package2/Raw9 typed roundtrip、Input/Output exact边界、source offset/overflow、13/14 words、37 header reserved bytes、全部13项binding字段漂移、逐前缀truncation、trailing/overlong/total溢出、short output、BootRoot generation/clock关系、copy tag/长度及receiver/business拒绝。Shared提供不同source sentinel/receiver Buffer编码，不能据此声称实际跨kernel重铸。

2 original Invocation controls核source观察与原context、Call/Audit/Grant/Budget一致，read-only前后不变，stale/foreign workspace generation/terminal/Send/delegation拒绝及Buffer offset独立归零。原Received envelope helper的finite成功路径用DescribeCapacity，无附件；第二项只观察Package请求，不执行实际Buffer交付或copy。

## 最终工件 SHA-256

| 工件 | 字节 | SHA-256 |
|---|---:|---|
| shared-final-v4 host binary | 4940840 | `640a1999de0e6f74fceaef49d7c71ff694f88cbaa95cdd732933b49452f6c775` |
| kernel-final-m1-v4 host binary | 54303576 | `e819052d32c0a6658ebbd3859bee10775a813a191ede157f61091598d213cf1a` |
| kernel-final-default-v4 host binary | 44096408 | `2af643e6c2988999d6f486ae374047f118fa907790d40c45feaeab0891ed99d3` |
| native-final-v4 libsos_kernel.rlib | 23192256 | `569df7a80c7cef1cd65b4ec5c998090ad1b8390f1010355bf6dc33a4eb2fb585` |
| native-final-v4 rmeta | 19725438 | `6303d6c7c32360b6b57a572bdb4ba05fa814d5756a8a151698d92a18d89ce314` |
| causal-pending-v4 host binary | 54303816 | `8a09ea295456944ff05fd6c064d0ad2286a47e656f53f62cb1bda6b7f8a0d00c` |

所有上述host artifact的Cargo JSON均fresh=false。执行时四Rust文件和规格文档的live/source-v4全等事实保存在`final-live-source-binding.json`。随后仅修正规格§3的UserId措辞：业务words不额外携带caller自报UserId，header origin仍保留内核观察的UserId/System/BootRoot投影并待channel/admission认证。原冻结文档SHA为`8de0ba8b05c94a1c6e86f2296a3dc0e5a402211eafcd068070d44507d0405420`；提交文档9623B、SHA为`3f002280bf74a80c646de49cc475cbc54e8c9e39320ecd6a5ce371d0e3ffd923`，单独保全于`documentation-corrections/`与`post-freeze-documentation-correction.json`。四Rust文件未变化，无需重建。Native rlib/rmeta单独按实际Cargo filenames保全在`native-final-v4-artifacts.json`；Native命令没有executable，不把空host artifact列表误称无产物。

raw dep-info保存两次各73份，第二次在causal Cargo完成之后，全部相同。它们包含自身absolute source路径，保存的是当时target产物，不宣称每份都属于final-v4；实际phase归属由原Cargo JSON与663-input map辨认。既有warning未混入本片修复。

## 审计、磁盘与后续

与现有review chat协调；其NoCargo源码review确认当前data helper没有将观察自动升级为authority，原local BootGenerationId语义可作本字段输入。reviewer独立执行最终留存二进制的13 codec与2 snapshot exact控制，15项各实际1 pass、RC0；原7项与补跑8项合并、不重复计数。root逐一核原stdout/stderr的字节/hash及实际结果、原两binary hash和663输入图前后回执；33份原回执/manifest/stdout/stderr复制保全于`independent-review-v4/`。综合回执24234B、SHA`7a1893625d3d7e574119ded3027030a4f05580395a225f9ef514719404fa5a0f`；root核验记录为`independent-review-v4-root-verification.json`。这些仍是host控制，不是跨VM admission/guest验收。review确认的UserId文档勘误已在原协议§3修正，未扩展Rust范围。

归档`20261007-b3-own-call-request-codec.tar.xz`完整保留源码、工件、原日志和校验索引。删除独占target前后均逐payload验证，清理日志保留在归档中；只清理本轮target，不删除其他agent或历史evidence资源。归档的最终字节/hash与实际释放量见后附实测记录。

没有交付HiveBase Wired binding、machine/assembly export permit、两端实际grant/admission、可信peer-origin与本地ObjectRef分离、receiver-local Invocation/Handle mint、实际Buffer/custody/copy、队列/in-flight/terminal/cancel/ack、Move/Secret、peer death/D90、NORMAL4 producer或两侧guest。没有第二in-flight registry、gateway daemon或proxy Process。下一片在原owner消费已固定请求合同并闭合保护的channel/export/收发，原3.1、B3/B4和2.2/2.3仍开放。

## 归档与清理实测

最终归档 **48294888B**，SHA-256 `7c01ab11cdcea90e4d58c370b97edeb52d68563b6ac4095b8dc782fa26caab83`。共3562份payload，917份regular、2645份仅归档内部hardlink；每份实际解压字节与SHA均核对索引。索引SHA-256 `38c1958d37c903c65f6caf47ad47fcbcd79277846c657f4154d02edfdfb60432`。

自有target实际删除746份文件、799925881B logical bytes（约763 MiB）。删除前核target与evidence无inode交集，删除后原evidence逐文件事实不变；清理记录归档于`logs/owned-target-cleanup.json`。保留其他agent的target与未提交改动。
