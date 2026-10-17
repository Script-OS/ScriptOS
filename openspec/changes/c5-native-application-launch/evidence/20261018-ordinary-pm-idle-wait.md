# 2026-10-18：普通 PM 空 Receive 后的 Endpoint Wait

基底 `11cfbe7821c53eb390a40ede22eba2039efdc3e2`。接 handoff 第 7 项的回收前进条件；本片完成空 Receive 的生产调用/路由窄修，`ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01` 的 active bounded progress 与 `ORDINARY-DYNAMIC-COMPLETION-ACK-01` 仍开放。

## 问题与最小修复

原 PM 空 Receive 的 WouldBlock/deadline/epoch no-effect 路径只 Yield。没有其他 Ready Thread 时，原 Yield 可以选回自身、直接 restore；PM 持续 Ready，无法依靠该循环进入原 idle resource driver。原 formal PM Wait 分流仅处理 StartPermit，Endpoint Wait 会误落 child-permit 叶。只补 completion 读取/ACK 也不能证明健康 PM 下回收能够前进。

PM 现持有一个本地 `endpoint_sequence`。空 Receive 后取 fresh deadline，调用既有 `wait_endpoint_request`，保存实际 `IpcWaitResult.readiness_sequence()`，包括 sequence 改变而 readiness=0 的观察，再尝试原 Receive。deadline/epoch 失败不建立 request custody，刷新下一次 attempt；其他失败沿原 fail-after-Ready 终端处理。请求在 Receive 与 Wait 间到达时，原 WaitCore level/sequence 使 Wait 立即返回；真正空队列才进入原 Waiting。原 pending StartPermit 的 Wait/Commit/Close/Reply unknown custody 循环未改。

formal 的健康 PM route 将 One/Endpoint 请求分到原 `formal_handle_active_endpoint_wait`。原叶重新验证当前 started root 的 exact tuple、机器批准的 provider-local handle、发布 route/package/workspace、Receive|WaitReceive、原表 snapshot、source/revocation、Ready/health/MM/handoff 和 VM/scheduler；仅该 PM 的 M1 endpoint、REQUEST_AVAILABLE 可通过，不开放任意 Endpoint、fault bit、WaitMany 或 TerminalOnly。原 machine grant 已含 WaitReceive，不增加权限、ABI、owner registry、BSS 或生产容量。是否真正 Waiting、恢复其他 target 或切 kernel idle，继续由原联合提交决定；拒绝不提交 scheduler/AS。

该修复允许原空闲 PM 真正挂起。在任意其他 Ready 负载下的公平推进、PM 持有待完成目标时的 bounded ProgressReclaim，以及正式 completion 权限/读取/DeathJournal/ACK，仍须后继实现。

## 分层执行证据

- PM M1 原 empty-Receive 测试按新行为重命名并扩展：SYSTEM/NORMAL 两 profile × 三种 no-effect Receive × 三种 Wait 结果；包括 sequence-only wake17、下一 Wait 仍带17、真实 SDK request-level 结果和 fresh deadline。PM 三配置保持18/18/11项，原其他测试名/体及 ignored 不变；这是 mock trap 上执行真实 server 逻辑。
- 新 PM route 测试用原生产 HandleTable32、真实 EndpointArena 和 sealed caller，核两 profile 正控及错profile/handle generation/provider/interface/revision/opset/package/workspace负控。ledger 是原 role/source projection fixture，不能签真实 PM-current Runtime。
- 新 IPC test 用原 fixture 容量、Policy、实际 Endpoint/Invocation/Reply/WaitCore：先真正空 Receive，分别在 Wait 前或 Waiting 提交后原 Invoke 入队；前者 Immediate，后者 exact wake，最后原 same call Receive/Reply/Close。没有人工发布 readiness。
- 这些是生产调用/路由与原机制的分层证据，没有同一真实 PM-current Runtime 的 Wait→VM→idle reclaim 整链行为执行，也未执行硬件/Guest。不能拼称完整健康 PM 释放或 completion handoff。

## 最终同源验证

原600个公开输入：4变、596与基底相同。四源为 process-manager.rs、formal_runtime.rs、production_runtime.rs、ipc_core.rs。source-final-v1.json SHA256 `26bf205e333e658ce655a1dbf2fe3954a2fcc50626449aaf313611be3f97aae9`；patch22368B SHA256 `929a9d49318142387e38aa822eea70f984968d9d5bf5335b249816e17c329df9`。

证据目录 `target/evidence/m1-20261018/ordinary-pm-idle-wait-v1/`。before.json 保留误复制的旧7b constraints/docs_scope；registration-correction-v1.json 明确撤销这两字段并登记本片生产 Wait 修复、四源/八文档与边界，SHA256 `99c69e01a453878b5f571373ddfd92c6e554d62d9a75623276c90d5337c2a28e`。scope-extension-v1.json 在编辑前增加 IPC race test。最终九门归一同600输入，source_stable/RC0，final-source-join-v1.json SHA256 `f2ec93942c2c57bbeb452426caa9f67a66d63df78b8f680cf2e1da21fe370cdc`。

| 最终运行 | 结果 | receipt SHA256 |
| --- | --- | --- |
| `host-v3` | formal1550 / 0fail / 5原ignored / 0filtered | `4abe140387c6c3d2c7d634a65a0c965dc9bbb36debc9111384478e96a6b22b30` |
| `default-v1` | default1171 / 0fail / 4原ignored / 0filtered | `00d3cb159423a906f65ec632a1c61bee7973285acdcf7eb2c89c90226a6932f3` |
| `pm-default-v1` | PM C3 18 / 0fail / 0filtered | `23e23a897136feb7987aacbf8214d7010bbebf2599b546ac159ff5e5a5a06a65` |
| `pm-c4-v1` | PM C4 18 / 0fail / 0filtered | `55cfd80d67c8fc606f23432e45931b2885d707d48d7375a7d4e4bc0fc3cea362` |
| `pm-m1-v1` | PM M1 11 / 0fail / 0filtered | `7a7ff4cf9764b98914039f308e8f161ccdfe16d381abeead65e64fe0e48eebc1` |
| `host-c4-v1` | 无test C4 lib check RC0 | `14718c91278e0b32f7a073f4460bfcd70eaea0dbb0df8164a814ec5edabe9d8d` |
| `rv64-v1` | pinned RV64生产lib check RC0 | `d9ecf0a4dd4b15be32b0ce6c57ef9cfce6d0a5874602a328179ff99e2b332755` |
| `codegen-v1` | pinned release Kernel ASM/LLVM RC0 | `9725cbfd3c590ecaa11ca0bbca30ab7ae3673786913a54a57fe34c42fad158f7` |
| `pm-codegen-v1` | 原producer flags的PM release ELF/ASM/LLVM RC0 | `1aa8e27a0d1eae98a6568a88edaac016cfcf8fb9690547383a7d3977a51aa257` |

全部 offline/locked、jobs2、incremental0；Host原32MiB测试栈、无测试过滤、容量和原 ignored 保留。RV64固定nightly-2026-07-20/custom target/build-std。PM ELF采用原 build-m1-machine.py 的 PM feature、非alloc build-std、PIE/linker/原COMMON_FLAGS，不需要 profile/私钥输入；另 emit ASM/LLVM/type-sizes，不代表13根机器 producer 已执行。

失败/中间状态全部保留：host-v1 是仅前三源的1549pass，不能签最终四源；host-v2 的新增 test 用错 `ReceiveResult::Empty` 和 `WaitResult.observed_sequence` 导致两项编译错，无执行通过结论；修为原 WouldBlock/readiness_sequence 后 host-v3 完整1550pass。没有缩 roster、过滤或扩大旧 fixture 容量。

## 实际产物与有限成本

Kernel实际 ASM17361589B SHA256 `b9d2aa857d28b87c9a7d7da28c44a18c5964cf907fecabc7431c2641449300f7`；LLVM58048416B SHA256 `eb4ec06fc1b50e0e009ec9694ad6c58354681b0d5ae200137009b3a981367586`。实际2593条 stack records、17个 exact symbols、5类布局见 report SHA256 `3cf8d03b425f4df0f28d0550f9997b2d01adf187e53799e0a9e75e896e99e1af`。

| 当前 actual Kernel 方法 | 单帧 bytes | memcpy/memset 调用数 |
| --- | ---: | ---: |
| formal_handle_wait | 160 | 0 |
| formal_handle_active_endpoint_wait | 3104 | 16 |
| commit_formal_endpoint_wait_in_place | 2304 | 10 |
| commit_formal_resumable_wait_deschedule | 112 | 0 |

PM实际 ELF64320B SHA256 `1d8e63d8b1d9d58507b2f41d158a2d8396690061f24231c560a074d2b6f5e1cd`；ASM45614B SHA256 `b248090274251c150f81981425f1f5aa9644f8a2bfbb550644c11ebd75edfbdc`；LLVM216846B SHA256 `a0db82df6ebb99448c904d012a5a0e1013dd4ea91f55588517848e762737aa96`。binary crate实际6条stack records：serve_ordinary_starts1504B/1memcpy、pm_main624B/0、entry272B/1；linked ELF .text33286B/.bss400B，report SHA256 `40bdd3a4cf4f9c449f43121efaae989060431be6ed90e128524981ce4c483edd`。

以上是本轮实际 component/local 成本，不相加签完整调用图、kernel linked BSS、SYSTEM/NORMAL53门或 Native 栈。完整 producer/资源/Guest/typed应用Ready/F1/F2/M1继续开放。没有读取/hash private key、opaque Source、raw disk 或 private handoff。

## 磁盘清理

两次lsof均无打开文件后，仅清除 root 本轮 `target/m1-f2-host`、`target/m1-f2-kernel`。已保留12个实际工件、C4 metadata和745项依赖/指纹；原缓存 allocated 毛量859496448B，不是保留证据后的净释放量。回执 cache-cleanup-v1/receipt.json；没有清理无关缓存。
