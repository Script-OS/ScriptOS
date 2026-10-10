# B1 M1 protected control 与 source 校验前置

2026-10-06。原 B1 2.3 的局部实现，基线 `76b48cfe`；独立初始内存审计 `3b3affde` 随后进入 main。本片没有完成 B1 2.2/2.3/2.5，原 raw-boot 入口仍拒绝 M1。

## 改动与授权边界

- 原 `BootMachinePolicy` 从完整 Manifest 明确选择 single-kernel 或 M1；M1 要求匹配 `c4-memory-import`，同时保存两侧 placement、topology、workspace 与原 slot/resource/roster。无 header 探测、默认 SYSTEM placement 或 v1 fallback。原 device admission 继续先于 I/O。
- 同一 boot-store 子模块提供 M1 current-policy recovery、严格 Ed25519 header 认证、Candidate/LastGood 选择、attempt ceiling/counter 和完整 source identity。控制页先按当前 epoch/digest/ceiling 过滤，后比较 record generation；并列拒绝。
- 两种格式共用原 `PolicyBoundBootStoreIo` 的控制页 WRITE、retire、同 queue epoch FLUSH 与 durability receipt。准备对象字段私有；M1 committed 值只在生产完成路径构造，提交 digest 绑定整个控制页及资源/policy/attempt/slot/header。错误与未完成路径不更新 authority state。
- committed InFlight 后核 exact source length/digest、topology/workspace、内层 canonical bundle/digests/sequence；只返回 `M1BootSourceView`。这里没有检查完整 root/kernel pair 批准，也没有生成 immutable source、loan、lease、handoff、Frozen 或 LastGood promotion。
- 为运行原 host 机制测试，修正原 boot-block test cfg 的 `REG_QUEUE_NOTIFY` 导入来源；生产代码不变。HiveBase test dependency 使用已锁定 ed25519-dalek3，未升级依赖。

## 验证

全部命令通过本片 runner 保存原 argv、cwd、受控 env、RC 和完整 stdout/stderr。stable 工具链实际版本/二进制摘要见 archive `toolchains.json`；offline、locked（首次 lock entry 更新除外）、jobs2、incremental0、`RUST_MIN_STACK=67108864`。

| 最终命令 | 结果及范围 |
|---|---|
| control-host `test --locked --offline --features c4-memory-import --lib -- --test-threads=1` | RC0，35 passed：原 boot-store12、boot-block12、新 M1 repo8、临时 scripted adapter3 |
| control-host 同命令无 feature | RC0，25 passed；含 M1 缺 memory import 的原副作用前拒绝 |
| `build --locked --offline -p hivebase --lib --release --features formal-boot,c4-memory-import --target riscv64gc-unknown-none-elf` | RC0，真实完整生产 library/codegen；未链接 boot/kernel ELF，未运行 guest |
| `check --locked --offline -p hivebase --lib --target riscv64gc-unknown-none-elf` | RC0，真实完整默认生产 library |

control-host 用绝对 path 编译仓库原 boot-store、M1 子模块/测试和 boot-block，未复制替换授权逻辑。3个 adapter 用例执行实际 begin/poll，覆盖 Pending、原 opposite control LBA、WRITE retire→FLUSH→Committed、重复完成、第二次提交及不同完整 policy 的拒绝；7类 WRITE/FLUSH submit/poll/retire 失败与错误 queue epoch 保持原状态。adapter completion 是脚本事实；原 boot-block 的12个机制用例也使用其原 fake registers/queue。物理 allocation、read、quiesce/closure 替身仍 panic。

因此这些结果证明 host 签名/状态门与控制事务逻辑，不证明真实盘持久化、DMA、物理 owner/lease、CSR/fence 或 guest。tiny bundles 只供 canonical source/auth 模型，不能表示实际 SYSTEM9/NORMAL4 artifacts。payload unit fixture 的手工 committed 值仅用于拒绝门；实际生产 commit 路径另外由3个 adapter 用例执行。

首次直接 host 编译 RC101（sbi-rt 的43个 RV64 register 错误）、首次 harness E0583/E0432/四处 Debug E0277，以及首次31 passed/1 failed的测试 fixture attempt14/13错误均保全。后者是正确 StaleTransition；只修改 fixture，使其按下一次 attempt14准备 state。无 SBI依赖或生产拒绝门放宽。Atlas database locked 时未执行 CLI indexing。

## 固定证据

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-protected-control.tar.xz)：1,015,976B，SHA-256 `00adb20a14f2ab2833869e53a405754735dee41dc058491413cea34476e94145`；342个成员，341个 manifest payload files，7,350,320B payload，所有成员逐字节与归档前 E 对账，所有 manifest hashes 一致。含最终 source/progress、原始日志/control、失败记录/源码、panic-only/最终 harness、完整 standalone Cargo manifest/lock、capture/run/archive 脚本。

编译输入最终闭包为130个 repository inputs、133个 raw depfiles、301个外部文件 hash-only、3个生成 harness inputs、missing0；相对 `src/lib.rs` 以显式 standalone manifest/cwd归属，`/tmp` 规范化到 `/private/tmp`。input-index 是最终固定源码闭包，早期失败诊断另有历史快照；不将早期可变源码冒充最终执行。库/测试 binary 只保存 hash，构建目录将在归档与 Git blob 对账后清理。Luna 只读产品 QA 为0具体缺陷。

## 原 B1 待交付

同一完整机器 provisioning、NORMAL 四根/两个 kernel 与实际 pair 核对、受保护读取/immutable parent、两个本地 loan/合法 terminal、私有 handoff 的完整关联、native kernel consumer、资源 freeze 与设备/guest 验收仍开放。该片是这些消费者的 control 前置，未接入原 raw-boot 的生产启动调用链。继续按 source spec §1/§1.1/§4交付，不能从 parser/view直接铸造 lease。
