# C1 ByteChannel 部分机制复审

本轮按 `c5-stream-terminal-foundation` 的 C1 交付、失败和 T1/T2 合同审查字节流核心及相邻 WaitCore、ObjectAuthority、Native ABI、EntryContract。审查对象是 `50944c5972788089af1e798e0a89df795105b1ce` 加四个明确冻结的实现文件；架构和实施计划另记工作树来源。结论只覆盖匿名有界队列的 host 机制，不代表 typed stream 已接入生产，也不代表 C1、STREAM-1、启动、登录、shell 或 `/app`、`/deps` 完成。

## 逐项结论

| 项 | task/spec 要求 | 实际检查与结论 |
|---|---|---|
| C01 | 唯一 typed 接口和 stdio slot | ByteSource=11、ByteSink=12 及 EntryContract 类型校验已存在，本次没有重新分配 handle tag。新模块只给出 readiness 和能力类别，read/write wire、opcode、rights、结果 codec 尚未固定。 |
| C02 | 有限 buffer/credit、checked 长度 | 一条 `[u8; N]` 队列共享全部端引用；拒绝零容量、零或过大的 atomic limit，以及超过 u32 的容量。credit 为 `N-len`，接受量受容量限制。`advance` 只在结果小于 N 时相加，回绕分支用减法，不依赖 wrapping arithmetic。实际 workspace 计费仍未接入。 |
| C03 | partial read/write、超过容量交错前进 | 大写入只接受可用 credit，读只消费请求与占用的较小值；回绕用两段复制。既有回绕与持续 producer/consumer 测试检查实际字节顺序，host 调用的交错不等于普通 guest 进程并发。 |
| C04 | 小写原子性和 writer 顺序 | 不超过公开 atomic limit 的写入采用整次接受或整次 WouldBlock，序列化依赖同一外层 gate。多个 writer 引用共享一条队列；尚无普通进程/handle 的并发接线。 |
| C05 | 背压可以真正等待 | 确认原子写不足 credit 与 WRITABLE level 存在错配：容量 8、limit 4、credit 2 时写 4 返回 WouldBlock，WRITABLE 仍为真；现有 WaitCore 即使 observed sequence 相等也立即返回。直接等待 WRITABLE 再重试会空转。现已明确使用已有 BROKEN interest 加失败写同门观察的 sequence，未增加新 interest bit；生产适配器仍待实现。 |
| C06 | credit 变化、注册窗口不丢唤醒 | WaitCore 的 prepare/register/recheck 与 sequence mismatch 已有实现。consumer 成功消费后即使 WRITABLE level 不变，也必须发布 sink sequence；WouldBlock 的 sequence 不能随后单独 poll。核心不自行发布，也不返回这一 sequence，故外层联合 gate 和真实 syscall 窗口仍需在接线切片验证。 |
| C07 | 最后 writer 关闭且 buffer 耗尽才 EOF | 重复 writer 关闭一份不产生 EOF；最后一份关闭后仍先读已接受字节，读尽才 EOF。零长度读不消费，也不强制返回 EOF。核心合同成立，D90 真实 attachment 与 launch escrow 中多余 writer 的释放仍 open。 |
| C08 | 全部 reader 关闭后 BrokenStream | 关闭一份重复 reader 不阻断剩余 reader；最后 reader 关闭 scrubs 全 ring 并归零占用，后续非空和零长度写均 BrokenStream。sink 必须在同门发布 BROKEN；既有 BROKEN level 也覆盖关闭后再取得当前 sequence 的等待。 |
| C09 | copyout 失败不消费或重复退款 | 两段 copyout 成功后才 scrub、移动 head 和减少 len；错误保留源数据与 credit。callback 可能已经写入用户目标的一部分，核心不承诺回滚用户缓冲区。实际 CapInvoke 的 copyin/copyout、映射寿命、权限预检仍未接入。 |
| C10 | 引用和 generation 不复活 | reader/writer 计数 checked_add，归零后 retain 失败；release 以外层 exact handle 引用正确性为前提。核心没有 generational arena、撤销或资源回收路由，不能据此签署 stale handle/D90。 |
| C11 | effect 与 Wait publication 联合提交 | 模块要求外层先 preflight 再改 queue、在同 gate 发布；当前只有调用方手工组合的 host 测试，没有联合 transaction 实现。sequence 耗尽、关闭和跨 arena rollback/终止必须由原 C1 剩余实现处理，不能把注释当证明。 |
| C12 | T2 普通包互传及后续 shell consumer | 现有 ObjectAuthority 的 WaitObjectAccess 只路由 Device，其他 kind 结构化拒绝；没有 stream 的实际 mint、typed CapInvoke、普通包 consumer。T2 依赖普通启动路径 F2，guest 随 C4/G3；这些是明确未完成的原 C1 工作，不能用 host 核心测试代签。 |
| C13 | OpenSpec 先立项、提交后可读取规范 | 当前 C1 proposal/design/tasks/implementation-plan 在工作树已存在并经 strict 校验；却引用尚未提交的 M1 设计。初步 Markdown 链接图得到 32 条未提交依赖、191,604 字节，工作树无缺链不等于 Git 上可读取。整套设计须单独审核并提交，不能夹进 C1 core，也不能只推没有 proposal/tasks 的代码。该链接图是交付范围清单，不是这 32 份文档的内容验收。 |

## C05 的原项目处理

确认条件在现有 C1 项目中处理，不另立重复 stream 项目，也不改动无关的 M1 架构债务。所需合同是：失败写在同一 channel/WaitCore gate 中观察并返回 sink sequence；原子 credit 不足时使用 `BROKEN` interest 等待该 sequence 变化；成功消费使 credit 增加时，即使可写 level 不变也发布；reader 全关发布 BROKEN；唤醒后重新执行 Write，Ready 不预留 credit。保留 `WRITABLE = credit > 0`，使大写 partial 和可以立即接受的小写继续前进。

实现方已经在 shared 注释与实际 WaitCore 组合测试中表达该合同。`WriteOutcome::WouldBlock` 当前仍不携带 sequence，核心也没有发布接线，因此本轮接受的是重试合同和有限机制组合，不是已经投入生产的阻塞写修复。

## 输入和验证

最终候选四源 SHA256：

| 文件 | SHA256 |
|---|---|
| `crates/shared/src/lib.rs` | `21c145d4b21551f9917ed62d56eb14de86fff1a6bd26400c4aad1e62164487ca` |
| `crates/shared/src/byte_stream.rs` | `501e38d9c33f9edef29311361f61135459d2880d67b7778882d5ab4a990ce50c` |
| `crates/sos-kernel/src/lib.rs` | `96a73962db17b4ab8f7432e92811a37937b89918abd9deb1303ef40b43adc9af` |
| `crates/sos-kernel/src/byte_channel.rs` | `35585fbf31ebcee37bdb1836489f170a761935f608098fc5b2f42615fd16d1c5` |

最终 host 树使用 570 个已声明构建输入的 Git50944 版本，加四个工作树 overlay，其中两条是新增路径，共 572 条；不是整份当前工作树的复制。初次捕获遇到实施方更新 `byte_channel.rs`，稳定性断言拒绝；这一旧捕获只作为精确哈希的旧核心反例输入，不能冒充最终候选。重新捕获的四源与实施方声明一致且采集前后稳定。

独立验证在 macOS arm64 / stable rustc 1.98.1、cargo 1.98.1 执行，offline，32MiB host thread stack。原始命令、输出、exit 和输入前后哈希保留在[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/c1-byte-channel-review-20261005/README.md)。

- 旧捕获的实际 kernel 库加独立 harness：四项测试通过，包含重复 Immediate 的反例、同 sequence 真正 Waiting、credit 2→3→4 在 level 不变时逐次唤醒与再次等待，以及最后 reader 关闭/关闭后以新 sequence 等待。旧捕获实际有八个测试声明，本轮没有执行那八项模块测试，也不沿用先前“七项”的描述。
- 第一版 close fixture 在 release 后才 preflight，顺序不符合目标合同；保留原 fixture 和通过日志，修正为先 preflight 再 release，仅重跑该用例并通过。这是审计 fixture 修正，不是生产代码修改。
- 最终候选直接运行 `cargo test -p sos-kernel --lib byte_channel --offline -- --test-threads=1`：九项通过，572 条输入在执行前后全部匹配最终冻结清单。
- 合计十四次执行、十三个唯一测试身份，其中一个重复身份是 close fixture 修正复跑。两轮都使用同一 Git50944 的 WaitCore，没有仿写等待逻辑，也没有采用新增 CREDIT_CHANGED 位。

原 C1 tasks 现只勾选 2.1 的 host 核心部分；2.2–2.4 明确保留未完成，design 和实施方案已记录 C05 的接线合同。未运行 RV64 ELF、正式 profile/stack/debt 门、签名 raw、QEMU、UART、登录、shell 或普通应用验收。

归档 1195 个成员全部通过大小与 SHA256 回读，两项 OpenSpec strict 和 diff check 为 RC0。归档回读通过后只清理本轮两个冻结源副本及独占 Cargo target，共 214,005,187 逻辑字节；清理后的归档复验仍通过，见证据目录的 cleanup 收据。生产源、其他构建目录及实际启动工件未改动。
