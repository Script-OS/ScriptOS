# A3 / M1 Audit 就绪探测的同盘重启故障（2026-10-22）

## 故障边界

128 MiB M1 signed generation 47 的严格普通主链首启与第一次同盘重启均为 `PASS`，`receipt.json` SHA-256 分别为 `3312b6f53e04822931e0b2489c98e117da3a6962f3d006f0463a955541a6c872`、`bb6f9e870867f7e374f7fe3315f16b3d6a89cc7a2b498a2c655e86c14a194fa1`。以第一次重启的原停止盘继续启动，第二次重启在第七个 SYSTEM Ready 后失败；严格 `FAIL` 收据 SHA-256 为 `d6624cca17398654cb952e55ef69423d7324e4a638a9aaa4e59cf35d5f11bd42`。RawStore 锚点仅从 generation 784、cursor 52936704 走到 generation 785、cursor 52953088；不能将这次失败归为物理满盘。

只读 GDB 诊断在 RawStore `dispatch` 看到 Audit domain 5 的 `DescribeCapacity`。该请求调用 `scan_domain_charge`，对当前 Audit claim 范围和对应 Object 做认证读取。第一次重启停止盘离线 mount 的同一域有 354 条 claim，完整核验成功，需 19 次 Ref 与 708 次 Object 页读取。第二次重启的诊断在 RawStore fail-stop 前记录到一笔 Block Invocation 等待返回 `KernelStatus::AuditUnavailable`（20），随后关闭返回 `ProcessExiting`（15）；失败返回地址位于 `RawStoreServiceOwner::dispatch` 的扫描错误路径。诊断观察器不是严格门，其 `events.jsonl` SHA-256 为 `c410d21e779d221b68d443e881fa8fea39958f1ae0335e82d4bcd3e0dc7e2743`。这证明了扫描期间的审计可用性失败；具体 spool 高水位瞬间值未观测。

## 失败的第一修复与最终接线

第一尝试将 `DescribeCapacity` 换成带 MM Buffer 的 `DescribeSession`，并提前申请窗口。generation 48 的完整已签构建虽通过，但严格首启在 SYSTEM Audit Ready 后停住；独立 Guest 诊断捕获 Audit 的 `ProcessExitDeclare(WrongState, stage 6)`，即 RawStore 发布前的 MM window acquire 失败。该 Guest 结果否定提前申请窗口的顺序；generation 48 严格 `FAIL` 收据 SHA-256 为 `12d22ce7e56e890d7b97286aa99b12a8faf2cc95ad93f861eb7642878ff05320`，不得继承其 Native/构建 PASS。诊断 `events.jsonl` SHA-256 为 `5778d23cfb3a6511c09a488b774ffc6bccf10ecc196c02c14a566d4968a7114f`。

当前接线恢复原顺序：SYSTEM Audit collecting Ready/Drain 后用无 Buffer 的 RawStore `ProbeReady=11` 等待 provider 挂载并真正 Published/Ready，再取得原唯一 64 KiB MM owner window，随后恢复与持久提交。Probe 的请求为零 inline/descriptor/附件，成功回复两个零 word，不计算 domain charge、不返回假容量。只有 `OperationDenied` 或 `WrongState` 的 pre-Start 无 Invocation 拒绝沿原规则重试。Audit 机器授权去掉 `DescribeCapacity=4` 并加入 `ProbeReady=11`，mask 为 `0x05f7`；其它 caller 的 `DescribeCapacity` 保持精确扫描。NORMAL Audit 未改。机器独立批准的 SYSTEM Native source 及 catalog 已按新实际 ELF/包重新计算，并通过 `root-profiles` 对照。

`cargo test --offline -p scriptos-system-services --lib --features 'm1-audit-durable,package-verification' -q` 为 520 passed、1 ignored；shared RawStore 19 个协议单元测试、五个授权测试、kernel Audit 路由 1 个测试、Package M1 SYSTEM/NORMAL 有限测试通过。Native sort 证明针对 Audit 与 system_boot 源指纹重新核对：本改动不触及 `select_prefix`、2048 条上限、排序输入类型或递归边界；`test-formal-native-sort-bounds.py` 12 项通过。generation 49 完整已签构建 `completed.json` SHA-256 为 `ce79b09b01c21f3134021cb31514402f1372fa294d807989667261be5875ad68`，`source_inputs_unchanged=true`；128 MiB `machine.raw` SHA-256 为 `d9d449efdf7fb98122221ccb146f257d7e0e3837858abc7ad1cf8ed196c3b4cd`，Native Stack/SP proof 收据 SHA-256 为 `97098cd2191626f9f6d141e48711a1bfe20ed96929501a54c2915877e7050156`。使用用户授权的既有 fixture 测试签名密钥，未将私钥字节写入证据。

generation 49 严格首启在 RawStore Ready 后停止前进，保留 `FAIL` 收据 SHA-256 `7fe18ff1c6c254d00df8d6b3831889da258970c930b338d5fd782ff1d9f073d9`。隔离盘/独立 GDB 端口的只读 Guest 诊断在 role 6 Ready 后观察到 Audit `ProbeReady=11` 的原 Kernel Start 回复 `[5,0,0,0]`，即 `UnsupportedOperation`；事件 SHA-256 `d4868fb1b1636000eb78f3cd3082f6d2f7d586efd149510dfc91b3e24e6fd74d`。根因是独立机器输入的 RawStore Invocation 规则表仍只有 op1–10，尽管 RawStore 端和 Audit grant/profile 已含 op11。现已增加 op11 零 inline/descriptor/attachment 的机器规则，并添加 kernel 对该规则与 Assembler 不授权的检查；须以新 generation 50 构建与 Guest 重新验证，不得将旧 FAIL 解释为修复成功。

generation 50 的完整已签构建 `completed.json` SHA-256 为 `2de4df74da9a8b78177833c452652a5b3ad25e3d5cb677bb4eb877e7bf9642c4`，`source_inputs_unchanged=true`；128 MiB `machine.raw` SHA-256 为 `cc1d523b64273b53d1507aa2c65faf536f5555a218eaf5bdbf303fd66a96cb3f`，Native Stack/SP proof 收据 SHA-256 为 `4b9eaaf483a635de8f9c3a951fe0f83fe90cfab4f0cdba10bc02d8eb74c7b424`。正式严格首启结果为 `PASS`，原 `receipt.json` SHA-256 为 `e832c565c8b8ceabaa5acae3dece616a14fc317b559fba61613c60bfc565a2ad`；九个 SYSTEM root Ready 后完成普通主链与 Completion 消费，`events.jsonl` 共 1519 条。这个结果关闭本代首启路径，尚不代签同盘多次重启。

以该首启的停止盘和收据为 parent，第一次严格同盘重启亦为 `PASS`，输入稳定、GDB/QEMU 均零退出、未超时；`receipt.json` SHA-256 为 `799684b441534833c908e1f427bde9ea5f044ce8392ce94f9eddda3dce6d2cf6`，`events.jsonl` 共 1482 条。它保留本代 parent 收据的精确 SHA-256 作为 ancestry；第二次同盘重启需从这份停止盘另验。

第二次严格同盘重启以第一次停止盘为 parent，九根尚未齐备时在 role8 Ready 后静默；保留原 `FAIL` 收据 SHA-256 `de0be343ded24f76cdae0cbfd33f15db52f07f096d4eee7a443bbf2038c3bda0`，输入稳定、未超时，GDB 由诊断者 SIGINT 收口，不将其说成自然 timeout。独立盘副本的只读 Guest 诊断捕获 SYSTEM Audit（role3）的 `ProcessExitDeclare(status=22 WrongState, reason=9)`，即持续批次 `audit_persistence::persist` 失败后由原入口统一声明退出；事件 SHA-256 `93e65a6435de1bcd12a57d32bde8a161605b80afb326ce229ace6d92c88c4f8e`。第二份聚焦诊断在退出前看到原 `Invocation::TakeResult` 成功复制 48 字节、随后正常 Close；从内核 `uaccess` 成功点读取的该份 canonical envelope 为 `transport=Success`、`delivery=Success`、`provider=ResourceExhausted(6)`、业务标量全零，事件 SHA-256 `f2f67aafd5df276386eef520803141c184f9511938a7dbb58bf9e2811ef2d107`。第三份只读 Invocation lineage 把该 exact handle 绑定到 Audit RawStore endpoint slot3 的 `CommitObjectPut=7`，事件 SHA-256 `c6f6a5fe369daec1ddc2176936814c057b97139d5959bda975cb6501439bb8fa`。

原停止盘离线读取 RawStore 双锚点：初始提交容量 66,060,288 字节；首启最新 generation 400、allocation cursor 26,353,664；第一次重启最新 generation 766、cursor 51,757,056；失败停止盘最新 generation 971、cursor 65,957,888，仅余 102,400 字节。这使 CommitObjectPut 的下一 COW write-set 遇到物理空间门成为强证据；原 provider 的 `InvalidAllocationCursor` 路径会返回 `ResourceExhausted`。单个 Raw 请求的 2048 次存储调用预算也使用同一 provider 状态，此次尚未捕获 provider 内部具体返回分支，不能从状态字单独排除该路径。ProbeReady 修复了旧的容量扫描就绪故障，但没有关闭 A3 的物理预留、普通准入暂停和满盘停止路径。

## 未代签

generation 50 的第二次链式同盘重启为近满盘时的 `ResourceExhausted` `FAIL`；首启及第一次重启 PASS 不代替继续增长后的恢复压力证明。原 Raw readiness 对 `OperationDenied` / `WrongState` 的跨逻辑调用总重试次数仍无界。其它 caller 的 `DescribeCapacity` 仍会扫描 claim，A3 的跨层成本、持续压力、高低水位、维护预留、满盘停止和 NORMAL 预算继续开放，不能由此次就绪探测修复代签。单纯增大镜像只推迟耗尽；C5 物理空间回收明确在 M1 之后，不把它混入本片。
