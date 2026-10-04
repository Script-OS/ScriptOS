# Boot 内容前 backing cleanup 实施记录

## 修改

`BootResidentGatewayAdapter::scrub_backing` 是 materializer 和 transport building tail 在 backing receipt 移入 resident authority 后共同调用的 journaled 清理入口。它现在从既有 correlation record 的 phase 选操作：`BackingLive`/`TerminalAbortAcquire` 用 `AbortAcquire`，`ContentLive`/`TerminalScrub` 用 `Scrub`。随后原 `release_page_classified` 仍逐项验证 resident generation、acquire operation、identity、live/terminal phase；未认证成功不会生成 `ScrubbedResidentReceipt`。原请求槽处理保留 authenticated rejection、同 operation id 的 uncertain retry、terminal replay 和 sticky quarantine。materializer 的逆序本地 token 回收顺序未改变。

## 实际验证

- `sos-kernel` 原 gateway 测试在 host 默认 feature 下 **17 passed**；C4 feature 下 **19 passed**。新增正式 trait 入口测试覆盖尚未初始化 semantic backing、Initialize 被认证拒绝后的 cleanup、`WouldBlock` 后相同 id 重发、terminal replay/stale 拒绝，以及 C4 transport BackingLive 的 `AbortAcquire` 和 `Transport` page kind。既有 ContentLive `Scrub`、cross-kind、uncertain、terminal、quarantine 测试继续通过。
- C4 `boot_generation::tests::initialize_failure_closes_all_materializing_backings_before_publication` 通过：14 个 backing 获取后首个 content Initialize 被 fixture 拒绝，materializer 报错，`abort_prepublication` 完成 14 次 journaled cleanup、归还 14 页、6 mappings 和 6 objects。既有 `rejected_backing_receipt_is_retained_for_exact_gateway_abort` 覆盖 receipt 尚未移入 resident 的另一条 abort 分支。
- C4 `boot_generation::tests::` 使用 `RUST_MIN_STACK=33554432` 与单线程运行 **104 passed**，其中包括完整 production materialization 失败后 source transaction 保留/重试、rollback digest、已发布页 cleanup 顺序。默认宿主线程栈运行该大模块时，独立的匿名内存测试先发生 stack overflow；以较大测试栈重跑后全通过。该测试环境限制与本次 gateway 修改无关。
- `cargo check --locked --offline -p sos-kernel --features c4-memory-import --lib --target riscv64gc-unknown-none-elf` 通过，使用 rustup stable 的 cargo/rustc 和独立 RV64 target 目录。
- `openspec validate boot-precontent-backing-cleanup --strict`、`rustfmt --check`、限定 diff check 通过。host Cargo 构建使用独立 `/tmp/scriptos-boot-cleanup-target`；测试结束后清理。

host fixture 验证 adapter wire 选择与 materializer journal 消费两层 seam；没有在同一进程接上真实 HiveBase，也没有运行签名 boot guest 故障注入。C4 transport 回归使用 adapter correlation record 和真实 request 编解码，未将测试制造的 acquire 状态冒称 materializer guest flow。正式 RootImage/HS close、PTE fence 和 C5 apply 仍由原验收门承担。
