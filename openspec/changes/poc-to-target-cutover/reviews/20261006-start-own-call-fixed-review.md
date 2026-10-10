# 启动 descriptor OwnCall 固定提交复核（2026-10-06）

输入固定为实施提交 `8d59bedf4e829402e361028b2804e2073bcb7fbd`，按原 [四项 task](../../start-descriptor-own-call-integrity/tasks.md)、[设计](../../start-descriptor-own-call-integrity/design.md)、[Native v9.1 §4.2](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)及当前 [v12.0](../../../../docs/interfaces/kernel-abi/native-abi-v12.0.md)核对。后续注释修正与 foreign Process D90 工作树均不作为本轮输入。

结论：原两个启动 consumer 静默忽略 DELEGATED 的 P2 输入缺陷已修复，四项 bounded task 与源码、独立 host 回归及实施收据一致。Root 固定 Git 重跑 **5 项 launch-route + 1 项 IPC delegation control，均 RC0**；生产差异只有两个三行拒绝门。没有新增问题，不新增 OpenSpec 实体。完整正式门、普通 guest 与 F1/BP1/B1/C5/C7 仍按原任务开放。

## 按原 task/spec 核对

以下行号均指固定 8d59，不使用当前工作树或 Atlas 的旧结构索引行号。

| 原要求 | 固定实现与验收证据 |
|---|---|
| 1.1：共享 shape 与 operation owner 分工 | `capability.rs:1315–1413` 继续只读当前 Buffer、检查 ABI/header/offset/count，并保留 optional parent；`kernel_abi.rs:1960–1986` 仍检查 OwnCall 的 zero context 和 DELEGATED 的 Reply 编码。Root 对父提交的源码比较确认 parser、IPC、Reply/MM consumer 与 GrantRestriction 没有改动。 |
| 1.1：两个启动入口在首个 mutation 前拒绝 | `lifecycle.rs:25579–25582` 在读取 descriptor 后、解析 authority/调用 `start_prepare` 前拒绝 parent；`25700–25703` 在解析 target slots/permit、调用 `start_stage_handles` 前拒绝。两处返回 `InvalidDescriptor`；不解析或消费 Reply，不改 identity/scope/deadline/预算。 |
| 1.2：Prepare 的 absent／installed／stale parent | `formal_route_launch_transaction_end_to_end` 经真实 reader 与 common dispatcher 拒绝三类 parent。`install_owner_reply:38865–38986` 用 InvocationAuthority 和 ReplyArena 创建 owner、安装本地 Reply，并读回 delegation grant/binding/refs；关闭同一 raw 后确认 StaleHandle。拒绝保留源表 snapshot、AS sealed generation/seal digest、空 Process/Permit 槽及 authority usage。 |
| 1.2：已有 staging 的拒绝保持原事务 | 同一测试先完成真实 Self+Move+Delegate 三槽 staging，再让 Stage 拒绝三类 parent；核对两表 snapshot、initial grant digest、Prepared permit/coordinator pin、Move escrow、Delegate grant、authority usage 和外部 retain/release。拒绝不触发 abort，不消费 Reply/Invocation；随后合法 OwnCall Stage 第四槽并 Commit 为 Live。 |
| 1.2：原控制与回收继续有效 | Root 的五个 `formal_route_` 回归覆盖正常 launch、非 canonical 输入、Close-before/after-Commit、fallback、stale authority 与容量失败；原完整 default/C4 suites覆盖正常 Commit/Abort/Close/D90。独立 IPC `reply_handle_seals_a_delegated_call_chain_across_two_providers` 仍经过原真实 delegated-call owner/integration 控制，RC0。 |
| 1.3：唯一 ABI 与独立 self 合同 | ABI 保持 12；op3 已在原 F1 4.1 的 `lifecycle.rs:25636–25639` 独立拒绝 parent。本片修原五处 consumer中的两个旧入口，第六处 self consumer未变。`ipc_core.rs:2579–2609` 继续按原 InvokeStart/Reply owner认证 parent；Reply result `4194–4202` 和 MM exact result `production_runtime.rs:2998` 继续显式拒绝它。 |
| 1.3：host／binary 与生产边界 | 实施 default/C4 全量分别1046/1144 passed，实际 `riscv64gc-unknown-none-elf` 普通 kernel release构建RC0；Root对保存的实际 ELF重新读回ELF64/EXEC/RISC-V、common dispatcher符号与absolute ABI `0xc`。这是该普通 binary 的编译/链接证据，完整 formal custom-target脚本未重跑，普通 assembler/PM/VU启动接线没有由此完成。 |
| 1.4：回填、证据与清理 | 原审计及 LIFE-1 回填已在实施提交完成。归档63成员/13份最终source与固定Git字节一致；491项实际构建输入在host/binary前后相同，Root逐项核对全部匹配8d59。strict/refs/diff/format收据通过。原错误成功观察保留为历史缺陷证据，不作为修复回归计数。专属Cargo清理有收据；Root自身临时树另行清理。 |

## 独立执行与收据边界

Root 从固定 Git 导出 Cargo/lock、crates、machines、targets **645** 项，保留 Git mode，首尾核对 bytes/SHA-256/mode，无源码 overlay：

```text
cargo test -p sos-kernel --lib --locked --offline formal_route_ -- --nocapture
RC0; 5 passed; 0 failed/ignored; 1041 filtered out

cargo test -p sos-kernel --lib --locked --offline \
  ipc_core::tests::reply_handle_seals_a_delegated_call_chain_across_two_providers \
  -- --nocapture --exact
RC0; 1 passed; 0 failed/ignored; 1045 filtered out
```

拒绝测试仍使用 fixture LaunchAuthority/AS/layout、NoopPublication 和 FormalObjects。真实 Reply/Invocation owner证明该 parent 实际安装、具有可用 grant/binding并可变 stale；它的 identity/Endpoint/policy仍由fixture提供，不是该负例的InvokeStart/Receive集成。独立IPC控制覆盖原委托链，但两者都没有实际ordinary VU、签名raw或QEMU执行。Root没有重新cross-build保存的kernel ELF，也没有将符号存在当作guest行为证明。

保存的实际kernel为 **1433464 bytes**，SHA-256 `5f21b880b8d781610b5e60cd15320af42530d09f02859bab10aa9ae0dc1de1b6`。构建使用stable工具链、原kernel linker、`panic=abort`及builtin bare-metal target；它与正式脚本的custom target/codegen门分开记录。命令HEAD记录为2b68，源指纹与最终8d59一致；后续50f只发布审计文档，不改变该产品输入。13份tar source只签收内容字节，Root冻结树另保留实际Git mode。

实施两次全量为2190次通过执行，存在跨配置重复；Root 5+1与实施局部5+1及全量也重复，均未相加为唯一测试总数。十四轮局部尝试包含一次错误exact filter的零匹配、fixture/helper编译或断言修正；全部原日志保留。最终default/C4/binary首次整组执行成功，Root本轮两次host执行也成功。只读库存初次文字matcher误报scope，校正后保留原失败JSON；未放宽产品检查或文档验收范围。

原完整ABI12正式门仍为PID `808/800`、裸HPA/GPA `624/610`所拒绝的 **RC1**，本片没有重跑或放宽该门。获批准immutable Assembly/exact target、machine scoped grant/User admission、Namespace、普通MM Prepared、正式普通launch consumer和M1体验继续开放。foreign Process observer的D90拒绝仍归[独立项目](../../process-observation-final-close-integrity/tasks.md)。登录、shell、`/app`、`/deps`仍须实际链路验收。

实施原始命令/失败与成功日志/实际ELF见[原证据](../../start-descriptor-own-call-integrity/evidence/20261006-start-own-call.md)及[原归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/start-descriptor-own-call-integrity/evidence/20261006-start-own-call.tar.xz)。Root执行日志、645输入、18份固定来源、source/ELF核验、只读库存和清理收据见[本轮归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-own-call-fixed-20261006.tar.gz)与[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/start-own-call-fixed-20261006-manifest.json)。Root未改产品实现、ABI、债务基线、checked profile或签名私钥。

**后续摘要勘误（2026-10-06）**：上文引用的完整ABI12原门还包含 `fixed_megapage 237/236`，先前摘要漏列；F1原正式日志已实际记录该第三项。本OwnCall片没有重跑完整门或新增该命中，原独立六例及ELF结论保持。三项固定来源、两个非用户映射测试反例及实施待独立验收的限定OpenSpec见[独立对账](20261006-debt-regression-delta-review.md)，原失败/证据包字节不改。
