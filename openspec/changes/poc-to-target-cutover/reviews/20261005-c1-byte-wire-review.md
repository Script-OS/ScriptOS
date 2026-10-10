# C1 Byte I/O wire 的有限独立复审

本轮按 `c5-stream-terminal-foundation` 的 2.2 逐项核对 shared 请求与结果 codec、Native ABI v10、stdio type 与流语义。两份候选源码没有发现阻断这个有限切片的问题；复审确认并由实施方在原 C1 项目内澄清了文档合同。**2.2 仍未完成，2.3–2.4 继续开放**：codec 能解码，不代表存在受权创建者、真实对象路由、WaitCore publication、计费或普通应用互传。

候选基线是 `f3a742a7aee5967b21b88434c8279c26666d4bf9`，仅 overlay 以下两份源码；独立 host 验证使用同一冻结输入，源码前后保持一致。最终 Git 发布核对另见本报告末尾。

| 候选源码 | SHA256 |
|---|---|
| `crates/shared/src/byte_stream.rs` | `1827c36fbebf1b0f6b525ffe1999400a36a146a8f7415eee0e513b2797754014` |
| `crates/shared/src/kernel_abi.rs` | `33f51a80c71cab59088ac182607433d1c7b81fd99170036f8d933c1949320186` |

## 按 task 和 spec 对账

| 项 | 原 task / 权威合同 | 核对结果 |
|---|---|---|
| W01 | 2.2；Native ABI v10 / EntryContract | 复用现有 ByteSource=11、ByteSink=12；stdin 为 Source，stdout/stderr 为 Sink。没有新增 tag 或把 stdio slot 当创建 authority。stdio 在本轮是静态合同核对，没有运行包或启动 InitialHandleTable。 |
| W02 | 2.2；AUTH-1 | Read/Write 均是按 target kind 隔离的 operation 1；各自 bit0 为 I/O，bit1 为 Wait。shared 只提供 wire 和 rights 名称，不持有对象表或铸造 handle。 |
| W03 | 2.2；Byte wire 请求 | mode=Blocking、两 inline word、无 attachment、零 deadline 和无 descriptor 构成一次立即返回的非阻塞尝试。Blocking 不等待数据或 credit；生产 grant 仍须按真实当前时间检查。后者尚未接线。 |
| W04 | 2.2；地址/长度与 AUTH-1 | 空请求只接受地址和长度同时为零；非空地址不得为零，地址加长度必须不溢出。同步 caller-local VA 不成为对象身份。decoder 不证明用户映射可读写；实际复制区间检查和失败无 channel effect 属于 2.3。 |
| W05 | 2.2；typed result | Bytes count 不超过请求，非空请求不得假报零进展；WouldBlock 不接受空请求或非零 count；EOF 只用于非空 Read；BrokenStream 只用于 Write，包含空写。未知 tag 和错误方向均拒绝。这里只解码成功 payload，不代替 a0 transport/authority 检查。 |
| W06 | 2.2；原 WaitCore | a3 仅携带同一 gate 观察到的 source/sink sequence，允许初始零。codec 不创建 sequence、不预留 credit；真实来源、generation 和 publication 未实现。 |
| W07 | 2.2；§2.22.2 原子写 | 原文“实际复制量可小于请求”没有限定原子写。按原始 a5 判定 AtomicWriteLimit 必须先于 credit 截短；否则把短 slice 传给现有 ByteChannel::write 会丢失原始小写的全有或全无要求。最终规格明确小写 credit 不足直接 WouldBlock，大写才可 partial。这是本轮确认并澄清的文档歧义，没有把尚不存在的生产 adapter 当作已发生的运行 bug。 |
| W08 | 2.2；未知 operation / meta | 当前 shared 对普通未知 I/O operation 返回 UnsupportedOperation；meta 范围沿原通用 decoder 和 dispatcher 分层。独立黑盒确认 op2 拒绝，而 ff03/ffffffff 可以通过 shared 结构解码。最终规格把“拒绝未知 operation”精确为“未知的非 meta I/O operation”，未借此重构全 ABI 或宣称该 probe 已执行实际 dispatcher。 |
| W09 | 2.2；唯一流 wire | §2.22.2 原 inline/Buffer 可选表述已收紧为匿名 ByteChannel v1 的唯一 caller-local range wire，链接同一规格；未保留第二种字节 payload 或隐式 Buffer attachment。文件、Terminal 与 Flush 的 provider 合同不由本有限 codec 签收。 |
| W10 | 2.2–2.3；等待与背压 | 保留 READABLE/EOF、WRITABLE/BROKEN；失败的小原子写以 BROKEN interest 和本次 exact sink sequence 等待。读消费返还 credit 时，即使 WRITABLE level 不变也须发布 sequence；Ready 不保留 credit。该语义与原核心复审一致，真实联合提交仍在 2.3。 |
| W11 | 2.2–2.4；创建/生命周期/预算 | 当前 ProcessSelf 只有 SnapshotControlBuffer、DescribeBootContext 和相应 rights，没有 Byte 创建权。tag、裸 caller、控制 Buffer 或保存的 snapshot 均不能替代创建 authority。实际双 handle 原子发布/abort、对象引用、Close/D90、Wait arena、origin charge 仍须在同一 authority gate 实现。 |
| W12 | 原 tasks；交付状态 | 2.1 的四源和 owner 收据已于 f3a 提交并推送。proposal/design/tasks/plan 已同步为 C1 host+codec 部分实施，C2–C4 仍是后续设计窗口。2.2 未勾选；没有用设计完成或 42 项 host codec 测试代签生产、T2 或 guest。 |

W07–W09 与 W12 均在已有 C1 项目中处理，没有另建重复项目或修改无关架构。实施方修正文档，Root 保持生产源码只读。按当前输入检查未确认新的运行时缺陷。

## 独立验证及边界

独立冻结 `crates/shared` 的 86 个 tracked 输入：84 项取基线 Git blob，以上两项使用稳定的 worktree overlay。冻结包含真实 include_bytes fixtures；未复制整个工作树，也未引入其它并行 WIP。直接以 rustc 1.98.1、edition 2021、default features 编译原 shared library test target，运行现有 ByteStream 2 项和 kernel_abi 40 项，42/42 通过。221 是列出的全部测试数量，只有上述 42 项被执行。

黑盒 probe 链接同一冻结 shared rlib，调用真实 decode_request，检查两种 target 各三个 operation。两轮输出相同，共12次观察、6个唯一案例；结果包装两次因缺失 manifest 字段失败，子进程精确数值 RC 没有落盘，因此不把 probe 列为已签收的 RC0 测试。它只提供 decoder 分层的直接输出，不持有 handle table、没有 I/O effect，也没有执行正式 trap。另一次最初盘点脚本解包错误发生在编译前。全部原始输出、错误和派生清单保留在[独立证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/c1-byte-wire-review-20261005/README.md)，不算成产品失败或新增测试覆盖。

本轮没有运行 Cargo、RV64 ELF、工件/栈/profile gate、签名、QEMU、实际 user copy、创建/Close/D90、Wait publication 或普通包。既有核心测试的历史证据见[C1 核心复审](20261005-c1-byte-channel-review.md)；本轮没有重跑或扩大其结论。当前 OS 能否完整登录、进入 shell、运行普通应用及 `/app`、`/deps`，仍须由各原任务的真实工件和端到端运行关闭。

## 最终发布核对

实施方提交 `3fd7ccc452fb141cae7ae8609b7a00e7555d05a1` 的父提交确为 f3a，变更恰好11路径；86项实际测试输入全部与该 commit 字节一致，两源码匹配上述 SHA，11个目标路径工作树没有漂移。独立 Git QA 的 live ls-remote 确认 origin/main 已指向该提交；其命令和输出保留在独立证据。C1 design/docs 已先于代码发布，此次没有将 Root 审计报告混入实施提交。这项 Git 核对不扩大测试范围。
