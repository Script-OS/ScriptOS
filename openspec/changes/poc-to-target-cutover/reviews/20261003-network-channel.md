# 网络 Channel 与 transport 逐项审计（2026-10-03）

基线HEAD：`3da143bd84b2b390bc6a36694a26a79b03cc0d40`。按NET-1、IPC §2.16.9/11、Device/SyncPolicy和M1范围核对26项。确认五项限定P2：[RX完成完整性](../../network-rx-completion-integrity/proposal.md)、[TX超时与custody](../../network-tx-completion-custody/proposal.md)、[virtqueue发布/通知](../../network-virtqueue-publication-integrity/proposal.md)、[旧服务DMA状态保存](../../legacy-net-dma-state-retention/proposal.md)、[RTT真实关联](../../network-roundtrip-metric-correlation/proposal.md)。均PROPOSED，未实施，不修改OS实现或原task勾选。

## Scope and evidence

NET-1仍TODO，目标是typed endpoint/Buffer、authenticated gateway、deadline/replay/idempotency及lore quarantine/SyncPolicy；它明确属于M1后置。当前[D139本机通道](../../../../docs/architecture/lifecycle/m1-runtime-composition.md#4-本机调用边界)没有网络协议或gateway daemon，不能用L2 echo证明跨VM typed通道完成，也不能因NET-1未实现而给M1新增网络硬门。D139等并行设计原文已冻结为本轮输入，未将其原文件纳入提交或代其开启apply。

本轮完整阅读`crates/net` Rust树、旧`service_net.rs`、`net_test.rs`、`netstat.rs`与host echo helper；核对旧PM创建/GO/切换消费者、run.sh判定及formal bin目录。没有宣称完整阅读大型旧PM/run.sh或全仓所有网络候选；局部Atlas空结果不构成全仓不存在消费者。Atlas `rx_reap`缓存坐标442与当前物理443不同，报告以实际源文件/SHA为准。

最终既有host测试17项唯一通过。最终隔离观察14条：13条执行未修改net rlib的方法，1条为旧服务初始化的source-derived reduced sequence。前一次primitive观察与编译器不匹配记录独立保留，重复不增加覆盖数。原stdout/stderr、argv、UTC/RC、toolchain、source/rlib SHA、冻结规范上下文、清理与只读复核器见[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/network-channel-20261003/README.md)。没有guest、真实NIC、socket流量、签名链或普通应用运行。

## Clause review

| ID | task/spec条款 | 当前实现与判定 |
|---|---|---|
| N01 | NET-1与M1验收范围 | plan NET-1、tasks backlog及m1正文一致后置。Channel POC保留不等于正式network/gateway；M1本机调用与网络认证层分开。 |
| N02 | 正式/legacy部署事实分层 | formal system-services bin目录11项无network服务；旧sos-services声明service-net/net-test，旧PM按需或H场景创建固定pid12。此局部部署清单不证明所有远程代码不存在。 |
| N03 | 应用使用统一渠道与结构化错误 | Channel提供send/recv/poll/metrics；NotReady、BufferTooSmall、DeviceError明确。双驱动同协议是POC机制事实，正式InterfaceId/schema/权限与可见性仍归NET-1。 |
| N04 | 控制面typed调用、数据面受控Buffer | 旧40-byte Message带offset/len，HPA字段被服务忽略，实际用pm预映射scratch。字节不塞IPC payload，但这不是BufferHandle Borrow/Move、range grant或per-call custody；不能直转为正式接口。 |
| N05 | caller/gateway身份由可信origin认证 | GO仅看magic，switch等沿旧PID消息路径；不是authenticated export/context。新IPC origin/delegation/epoch与不可见错误由已有NET-1/IPC任务持有，未证明旧sender字段可由普通用户伪造，不另写利用结论。 |
| N06 | 设备与DMA必须有exact owner | VirtioChannel持裸MMIO/DMA VA/HPA，扫描固定8槽；旧服务映射全块。正式Device lease、Pinned/bounce、停止收尾不得由这些整数代签，已属DEV/FINAL迁移边界，不新建第二个owner。 |
| N07 | 完整RX id在地址计算前验证 | **P2/已观察**：32-bit used.id先as u16；65536被当0且返回正常字节，128映到TX池并在状态修改后panic。拒绝必须先于任何copy/refill/metrics，不以panic充当校验。 |
| N08 | RX长度不超过原descriptor | **P2/已观察**：只比较减header后的caller buffer大小；len2049、out2039返回Ok且最后一字节来自下一RX槽。真实descriptor容量2048由fill_rx_desc设置；caller大不能授权相邻槽。 |
| N09 | used距离与错误类别明确 | **同一RX提案**：used.idx从0到129仍消费一条，未校验capacity/outstanding。len9错误返回BufferTooSmall并保留坏head；有效帧caller不足的控制组确实保留cursor/metrics。malformed与caller不足须分开。 |
| N10 | TX完成绑定原pending提交 | **P2/已观察**：tx_reap只判idx!=used_tx；一条提交、used.idx2、id127仍Ok。没有exact pending id/delta共同匹配。 |
| N11 | 已发布超时不是无效果失败 | **同一TX提案/已观察**：首send超时DeviceError后，迟到id0/idx1使第二send返回Ok，虽然avail.idx2且仅旧帧被确认。不得将未知结果改为下一帧成功或自动重发。 |
| N12 | 未确认DMA禁止复用 | **同一TX提案/已观察**：used始终0，129次send均DeviceError但avail推进129，最初slot0 payload由0变128。旧服务ERR_DEVICE后仍收下一请求；只有确认device stop/reset才能释放或重用。 |
| N13 | descriptor/entry先于avail.idx发布 | **P2/源码确认**：TX在idx后才Release，RX refill没有idx前Release。Device可在看见idx后读取descriptor，事后屏障不能代替发布点屏障。纳入独立publication提案。 |
| N14 | observed used.idx先于completion/payload读取 | **同一publication提案/源码确认**：TX/RX在idx读取前Acquire，推进分支后没有对应Acquire；MMIO notify还须有目标memory→I/O顺序。未执行本轮RV64 lowering或观测真实弱序故障，不拿host序列代签。 |
| N15 | RX重填后完成通知闭环 | **同一publication提案/已观察**：modeled init预填128，recv重填至129，但flags0时QueueNotify sentinel未改变，poll也是空。只有init kick0和send kick1，service未补RX kick；不声称本轮已复现真实第129包停顿。 |
| N16 | 初始化保留exact GO DMA地址 | **P2/源码确认+reduced sequence**：先写STATE_DMA_HPA，再clear覆盖它。simulated-first时首次switch virtio读0；H原验证只virtio→simulated。未执行service binary或真实switch，不把归零模型叫作guest复现。 |
| N17 | RTT关联帧而非独立队列槽号 | **P2/primitive观察**：TX0@100、同payload RX0/3@200分别记100/200；tx_times[rxid]没有帧关联。原test承认未发送槽now-0；TX used只证明设备读取，不能证明对端echo。RTT由现有bench持有真实关联。 |
| N18 | simulated有真实有界数据与延迟 | 8×2048队列、已映射caller storage、clock deadline、按frame长推进ready。7项既有测试覆盖byte-exact、limit/full/oversize、caller不足不消费和metrics；不是返回空成功。长期积压释放、clock wrap、limits变更和全部算术边界本轮未覆盖。 |
| N19 | clock/metrics与平台profile区分 | TICKS_PER_SEC固定10MHz、start0哨兵、u64算术是POC事实；目标timebase来自受控平台，不能用该常量治理所有机器。没有新增时钟authority或把数字副本当正式时间规格。长期metrics范围属NET-1测量接口，当前RTT修正不扩成监控系统。 |
| N20 | 性能透明不掩盖请求容量差异 | virtio L2上限2038（2048含10B头），simulated2048，旧服务只先限2048。Channel本身已声明各驱动上限，不能仅凭差异判实现违约；正式统一endpoint须明确准入/可用容量，留原NET-1定义。 |
| N21 | legacy feature与现代Device合同分层 | 实现明确仅Version1、features0、QueuePFN/align4。lib/service头仍残留modern/FEATURES_OK叙述，而真实代码拒绝Version2；当前不据旧注释宣称现代驱动完成，按原FINAL-1注释/manifest删除任务收敛。 |
| N22 | host echo是测试夹具而非gateway | helper仅localhost18001长度前缀回显，有65536上限及60ms间隔；未认证远端、加密、replay或idempotency。其sleep保证不能作为生产包边界/流重组策略，未启动helper或发流量。 |
| N23 | deadline、断链、epoch与unknown重试 | 旧TX循环次数上限与net_test20000次yield不等于传递absolute deadline。真实跨机器必须绑定peer/workspace/interface/channel generation并禁止未知mutation重放；这些缺口归既有NET-1，不新造占位transport实现。 |
| N24 | 同步入口quarantine/SyncPolicy | HiveBase正文规定temp不传播、safe opt-in/E2E、data按policy、package只由Store。当前审查的L2 demo没有同步admission或assembly输入通道，不能替lore/Package Store签同步隔离完成，也不凭局部代码断言外部lore无同步能力。 |
| N25 | 现有验证覆盖与新增问题对照 | 17声明=3channel+7sim+7virtio；通过不覆盖malformed completion、late ack、超过queuecap持续RX、sim-first切换和RTT关联。旧run.sh H仅两轮8帧及virtio吞吐比较，不是本轮已运行证据。 |
| N26 | 退出与ordinary运行门不冒领 | 旧shutdown请求/PM批准最终exit不构成typed DeviceStop/D90 DMA receipt。新的五个提案都不接入正式启动；登录、shell、普通/app/deps仍归已有C5切片，不改变M1门或并行设计状态。 |

## Observations and limits

最后一组observer先在owned memory中模拟legacy寄存器，再执行实际unchanged rlib的init/setup/prefill；device completion由host写入owned used ring。全部指针留在已分配2MiB backing和aligned MMIO-like数组，没有任意地址/外部设备。控制组返回`AB`；caller不足不复制、不推进avail或metrics。id128的观察捕获panic，但已复制TX marker119、破坏avail头为34149并记rx_frames1，说明拒绝必须前置。

TX观察通过实际Channel::send执行：旧确认导致第二send假成功；129次timeout重用slot0。wrong id/delta观察走实际tx_enqueue/tx_reap。两个RTT观察只走primitive提交/回收，非完整send→真实echo；DMA状态的第14条只是手写缩减序列，源码写/clear范围和switch读路径才是本问题的直接证据。其kind字段与13条rlib执行明确区分。

[VirtIO 1.2 §2.7.8/§2.7.10/§2.7.13](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)支持used id/len、发布点与未协商event-index时的通知判断；[RISC-V RVWMO的Memory/I/O Ordering](https://docs.riscv.org/reference/isa/v20260120/unpriv/mm-eplan.html)明确memory与I/O的fence集合不同。legacy len历史例外不授权越过descriptor capacity；本驱动使用len来决定copy，必须有界。当前通知观察只证明CPU未写modeled寄存器；硬件屏障位置由源序确认，未观察真正DMA乱序、NIC停顿或正式用户可达故障。block的已有ordering提案继续限定在其authority adapter，不借本轮修改block实现。

## Validation and preservation

首轮cargo测试与build使用absolute stable cargo，但未显式RUSTC，实际由PATH选Homebrew rustc。直接stable-rustc链接发生E0514，原错误/runner保留。之后独立缓存显式固定RUSTC/RUSTDOC，17项测试与build均RC0；真实cargo/rustc均1.98.1，build和toolchain命令不计测试。最终observer link/observe RC0，14条JSON与原stdout对账。首轮17项与primitive14条只是历史重复，不报34 tests/28独立观察。

24项最初输入包括19项源码/Cargo和5项工作树设计输入；这些在执行前后SHA一致。最终出版保留其快照与34项foreign tracked基线，本轮只为README/plan加入审计索引和提案导航，保留并行M1内容。原task/spec及OS Rust实现未改。两项owned Cargo缓存和observer binary清理记录存于证据；不清理他人缓存。OpenSpec strict分别验证五个提案和umbrella；所有25项实现task保持未勾选。
