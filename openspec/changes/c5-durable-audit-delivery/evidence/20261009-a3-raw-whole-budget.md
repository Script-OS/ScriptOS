# A3 2.3d.4：Raw 单请求存储工作上限

本证据只验收已 Ready Raw 请求的累计存储工作，以及首次设备写入前的整段提交计划预检。父项 2.3d、A3 和完整 M1 保持 OPEN。

## 实现与边界

`RAW_STORE_REQUEST_MAX_STORAGE_INVOCATIONS = 2048` 进入 Raw Ready preimage；原 owner 在授权和 typed decode 后仅初始化一次 `u32` 余额 2047，计入已创建的父 Raw Start。ReadRef、ReadObjectRange、DescribeCapacity 完整 claim-range/Object lookup、mutation admission、树重写及 durable plan 共同借用同一个余额与原绝对 deadline。每次 Block 尝试在 `call_once` 前扣一次；单页仍最多四次尝试。没有新增 owner、wire、缓存或全局 counter。

余额零不发新调用，也不追加末次 yield；最后一次允许的成功仍成功。读或尚未有 successful Write 的效果自由队列耗尽返回原 Provider(ResourceExhausted)，已 Write 后的耗尽、Flush 耗尽和未知效果保持 Fatal。原 typed error、cancel、custody 和 close 门保留。

`write_set_page_count()` 原类型为 usize。首次 render/Write 前用 checked usize 算术核 `4 × (W + 4) <= remaining`：W 个 write-set 页，加 transaction 页、inactive anchor 页和两次 Flush，各按四次尝试保守计算。该预检不预扣、退款或重置；实际尝试消费同账。预检拒绝仍走原 `recover_before_device_effect`、drop、mounted 恢复和 scratch scrub；计划阶段没有新增 Block read。pre-Ready bootstrap 不伪造 runtime 余额。

## 实际测试与工件

Root 实际 host-v31 使用原 offline/locked、jobs=2、incremental=0 和 nightly-2026-07-20 配方：services 321、shared 614、kernel 1250、packaging 419，共 **2604 passed / 0 failed / 30 ignored**，66 suites、64 个实际 ARM64 binary。当前、before/after、frozen host31 和 producer15 的全部 633 个源输入一致。新生产 helper 测试覆盖跨逻辑请求累计、混合重试、零余额无调用/末 yield、同 deadline、首 Write 与后续 Write/Flush 边界；没有声称 mock 执行了完整 Raw plan。

focused-v30 的 services 321 与 Raw Ready 两个测试通过；旧 named14 aggregate pin 实际 RC101（458 filtered），旧源和实际 binary 已保留。按实际输出更新新 Ready 域的 aggregate golden 为 `9d9a3789d36c053ccde9bdb699687b650e423eadd1e4bb84fc5bac71ecf81e71`，随后完整 host31 通过。v30→v31 仅 system_boot.rs golden/comment 变化。

原 producer-v15 实际 20 次调用、17 个输出；没有修改原 producer 或私钥。新 ELF 使用原函数、AWK、sort guard 和预算执行资源门：

| 原门 | 实际结果 |
|---|---|
| Raw VU/call-depth | `_start` 65,472 / 131,072 字节 |
| kernel call-depth | bootstrap 64,272 / 65,536；全部 51 个 runtime roots 通过；D130 236,720 / 507,904 |
| HS stack | `_start` 123,552 / 131,072 字节 |
| Assembler VU/call-depth | `_start` 29,744 / 131,072 字节，仅有限资源证明 |

四门 RC0，原输入 before/after 稳定。完整 runtime 调用闭包的源码核对确认一个 initializer、31 个借用参数、18 个原读 callsite，以及 plan 的三类 Write/two Flush、零新增 Block read。原七个 custody 与六个 cleanup 函数逐字不变；这些是源码和实际新 ELF 的有限绑定，不替代完整 plan 的设备执行。

17 个输出冻结后，Root 清理本轮 native-v15 target **1,598,005,614 字节**；输出和受保护固件哈希不变。host target 保留复用，其他 agent 的 target 与工作树不清理。

## 验收与历史

Root source inventory 实际 RC0；Root execution adoption v2 实际 RC0，receipt SHA256 `0258e28fdac471954d9846ed7f3f10e78b85104a90c10b0df094291e381eb8bc`。它绑定 host 实际/保留 binary、633 源、focused30 历史、20-call producer、17 输出、四资源门和清理事实。v1 adoption 因自身 regular-file 检查拒绝 LLVM readelf symlink 而 RC1，在产品检查完成前停止；保留原 runner、partial reference 与 failure note，v2 只解析原 gate tool 的实际目标后核字节/hash/mode。

独立 reviewer v49 接受 host31：全部 64 actual/retained binary 字节与 mode 相等，66 suites 逐项核对，2073 输入三个阶段稳定，当前源漂移 0；reader/report 和接受 envelope 随本证据封存。native/四门及最终归档的独立复审另行记录，不把收到候选脚本当作接受。

归档引用已提交 d3 manifest SHA256 `468b3280aecd7ff1cd4d892568633ce5052fef45db630c9c09d544f23e94d42e` 的 630 个未变源，新增三个源 blob 与 focused30 的旧 pin，保留实际 host、producer、资源报告及 Root adoption 历史。原门脚本不属于 633 源；Rust sort 的三个 pinned 源是编译器 std `core/src/slice/sort`，不混称 Package 模块。未执行的 curation v1 成员/路径错误与修正 v2 均保留。

## 未验收范围

本轮没有新 guest、同盘重启或持续压力执行。2048 是单个 Raw 请求的有限上限，不能证明与其他 Pending 并存时的全局创建序窗口安全；合法较大扫描可能因这个独立成本界拒绝。MM、pre-Ready 恢复、维护/终止预留、普通高低水位、正净额度、NORMAL B3、A4/A5、普通 Start/login/shell/app/deps 继续由既有开放项交付。此前 strict SYSTEM9 首次 Ready 的证据沿原 producer14 单独提交，不能替代本轮验收或解释旧八 Ready timeout 的原因。

## 最终封存

Root archive 实际 RC0：**457 tar members / 456 payload**，gzip **103,020,123 字节**，三个不超过 40 MiB 的分片，完整 tar stream **487,127,040 字节**。重拼 hash、全部 regular member 大小/mode/SHA、源 after 稳定与显式 gzip EOF/CRC 均通过；临时完整 tar 已删除。见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-raw-whole-budget-manifest.json)，SHA256 `1412c80db8e068d4e816118213e3eb5981609283703d99ffe5581f5e95d9327d`。归档内有限 note 为封存前的同文快照，以上最终统计在封存后追加。

独立 reviewer v50 随后接受 producer15：20 calls/17 artifact、原 stdout/receipt/保留字节一致，39 post-ELF、7 includes 和 633 源的 frozen/current 绑定，1575 输入三个阶段稳定。其 journal SHA256 `3eaae1fc83106a647d44ef40e84667b286996dc25c0c2da812e1a72f540c5aae`；四门和最终归档仍由 reviewer 继续独立审阅，Root 原实际验收已完成。
