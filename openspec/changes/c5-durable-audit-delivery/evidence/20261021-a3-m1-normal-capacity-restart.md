# A3 / M1 normal RawStore 第二次启动的有限容量证据（2026-10-21）

## 改动与边界

`machines/qemu-virt-m1-c3.rs` 保留历史 C3 的 96 MiB 镜像常量，另给 M1 writer 一个 128 MiB 镜像长度。受保护前缀和两个 32 MiB slot 不动；normal RawStore 仍从 LBA 133120（65 MiB）开始，长度从 31 MiB 增至 63 MiB。`build-m1-machine` 的初始 Blueprint 预置几何和最终镜像 writer 使用同一 M1 长度。RawStore mount 原有 committed-capacity 上限为 1 GiB；本改动没有更改格式、回收、Audit 记录内容或运行期授权。

这是对原 31 MiB 盘在重启第九个 SYSTEM Ready 之前耗尽的有限 M1 盘预算修正，不关闭 A3 的持续压力、高低水位、维护预留或满盘停止。详见 [原失败盘](../../c5-service-startup-blueprint/evidence/20261021-bp2-last-usable-fresh-and-restart-boundary.md)。

## 已完成的本机验证

- `cargo check --offline -p packaging --bin build-m1-machine -q`、`git diff --check`：通过。正式 signed generation 47 的 `completed.json` SHA-256 为 `b216d9fc779ca042c45a2b56a5417ab29d8a96fa54c5d28a9e433dc3f74f379f`；`source_inputs_unchanged=true`，`machine.raw` 实际 134217728 字节。外部 provenance/boot 测试密钥由用户授权，密钥字节未进入证据。
- 原严格 `--native-namespace-mainline --ordinary-completion-consume` 首启 Guest 为 `PASS`，1518 个事件，`inputs_stable=true`、无超时、GDB/QEMU 退出码 0；`receipt.json` SHA-256 为 `3dcf771cd0288e037ea69c11ef1f6c4d12e6bc4cea1c41c13ce45ad35d03e092`。
- 从该 PASS 的停止盘复制出独立重启盘，使用同一 signed boot ELF/firmware 的 GDB 诊断观察到九个 SYSTEM root 的 canonical Ready request/reply，随后到达 `diagnostic_post_nine_restore`。此诊断在第九个 Ready 后主动停止，不能作为普通 Namespace/completion 消费或严格重启 PASS。
- 对该停止盘的 63 MiB normal 切片执行原 `raw_store_mount::mount` 与 Ref/Object verifier：anchor generation 705，committed capacity 66060288 字节，Ref tree root offset 47570944。原 Assembly/Selection journal Head 保持 seq 343、ObjectId `b3926a77b645a0aa982e022b8764f33622ab0904cb47fbec3118ab4b47048c6a`；初始 Selection、configuration 及首启更新的 last-usable Selection retention Ref 均可按精确键读回。Audit Head 从首启 seq 400 增至 seq 705；末批 `cut=15048`、99 条 delivered，来源中 RawStore 86 条、Audit 7 条、assembler 6 条。不存在以跳过 Audit Head 换取第九个 Ready 的证据。
- 完整普通 completion 同盘重启的一次严格 Guest 运行到达 `M1_ORDINARY_COMPLETION_CONSUME_PASS`，GDB/QEMU 退出码 0、无超时、输入稳定、1478 个事件，但该次严格收据为 `FAIL`：旧 reducer 把首次写入的空 Completion Head CAS 预期错误地套在重启上。公开 descriptor 实际携带首启 Head ObjectId `e7855343ff2b14e8561e4937486af1d5e1d0122a157710e0c2ea00291d8234c9`、ref sequence 396；新 Head 为 `5a887f3c09436de42d404ae0459394f9536124d300a6344d58a64882c701eae2`、sequence 784。停止盘独立 mount 的 completion Head 同样为后一对，1392 字节历史对象的 previous pair 精确引用前一对；anchor generation 786，last-usable retention Ref 仍可读。这个旧严格 FAIL 不作为 PASS 代签。
- reducer 现从精确验证的父首启收据取得上一 Head pair，同时核子运行的 Head CAS 预期对与 history frame 的 previous pair；retention CAS 仍要求 absent。针对错误父 scope、文件集合、fixture、冻结观察器及 previous pair 的 74 项合成测试通过。冻结最新版 verifier 的严格父首启为 `PASS`：1518 个事件、无超时、输入稳定，GDB/QEMU 退出码 0；`receipt.json` SHA-256 `a2c79f6b1c7da67e599f40b6a8cdb811fbf95251146bff84d415eca4cc9799a8`。父停止盘独立 mount 的 Completion Head 为 ObjectId `823fe8cd53d75a88d23d61d2c3a456e1cd813c0fc39519b095cbd1eeafd030ec`、ref sequence 396，history previous 为空；Audit Head seq 400，last-usable retention Ref 可读。
- 以该父收据及原停止盘启动的完整 `--native-namespace-mainline --ordinary-completion-consume` 严格重启为 `PASS`：1477 个事件、无超时、输入稳定，GDB/QEMU 退出码 0；父收据 pin 精确匹配，子 `receipt.json` SHA-256 `75cc573fd75b0bc5d0e73dee941b47b6a72e47bf3c8fb178e9c9f3835aa37158`。子停止盘独立 mount：anchor generation 786、Ref tree root offset 53055488，Completion Head ObjectId `ad59b09424843c84b6a85b41c6e8bde09de1e8053bec470d8a9ed4f9743b8f87`、ref sequence 784，1392 字节历史对象的 previous pair 精确指向父 Head；Assembly/Selection journal Head 仍为 seq 343，last-usable retention Ref 仍可读。Audit Head 升至 seq 786，末批 `cut=18909`、99 条 delivered，来源有 RawStore 73、Audit 13、assembler 13。

## 尚未代签

从首启到第二次启动，第九个 Ready 停点的 Ref tree root 向后增长约 21 MiB，严格完整消费后的 root 继续增至 53055488；仍有持续维护增长。63 MiB normal 区证明这一次同盘完整普通主链重启，不证明第三次启动或稳态净释放。A3 2.3r、2.3d 和 2.3 保持开放。

下一步水位门不能直接使用现有 `DescribeCapacity` 两个 inline words 的差值：它们分别是 committed 容量和**当前 caller domain 的逻辑 claim 收费字节**，没有包含其它 domain 或 allocation/ref/tree 的物理增长。原 `DescribeSession` 的 charged-pages 观察也不是直接可用的 free-pages/维护预留合同。A3 须在 RawStore 原全局物理账上定义准确的可用预算观察，再核维护写入峰值与普通准入暂停/恢复；不能把这次增盘代替该门。
