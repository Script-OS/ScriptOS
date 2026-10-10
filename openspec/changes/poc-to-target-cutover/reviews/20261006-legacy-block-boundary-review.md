# B 块读回归的任务与请求边界复核

按固定产品提交 `569110284e60de1f4872e2d8966e7b7b2fb976ba` 复核[既有项目](../../legacy-secondary-workspace-block-regression/proposal.md)的四项任务、原调用链和归档证据。**四项任务仍开放。** 已确认的完成关联、回收与地址猜测债务仍由 [LB13–LB17](20261004-legacy-block.md)、[C6 J3](../../c6-m1-cutover-rehearsal/implementation-plan.md)及[C7 K1](../../c7-m1-production-cutover/implementation-plan.md)承接；本轮不新增 legacy 升级项目，也不修改 OS 实现。

## Task/spec 逐项结论

| 原任务 | 当前证据与本轮结论 | 仍需完成 |
|---|---|---|
| 1.1 保全失败及实际来源 | 原未插桩二进制在 A→B cmp/HELLO→A cmp→B 再 cmp 后重现 block 2144；ready-restored 仍失败；late-observed 在保留原 Err 时观察同一 A 请求迟到完成。40 次独立观察均在首次 A→B 到达 B shell | 同一候选输入下分别记录首次切换、完整往返、实际 GO/DMA/queue 完成来源；不能将首次切换成功代签往返或原首次 B 填充故障的根因 |
| 1.2 裁定最小修改及归属 | 同次观察已说明 poll 耗尽不是 B 地址识别依据，STATUS=7 写回也不是充分修复。源码边界见下表 | 先确定实际地址来源及未完成请求的退休责任，再选择已有消费者内的最小闭环或原 C6/C7 替代。尚无完整唯一根因或生产修改裁定 |
| 1.3 修复、读取与生命周期 | 原 A/B cmp、HELLO 和首次 B shell 是旧路径的受控观察 | 在选定修改后重验 A NORMAL、B 读取/shell及生命周期，H与完整 VERIFY 独立汇合；控制器 TERM 不能折算为自然退出 |
| 1.4 strict、来源和清理 | 本轮只做既有归档读回与静态复核，task/design补明确诊断范围，strict与发布检查另存 | 本轮文档检查不代签尚未执行的修改、guest或生命周期出口；D124 modern-only与C5登录/app-deps范围保持 |

该 change 的 `skip_specs: true` 保持：它处理已保留的回归，不定义第二个 Block ABI、B 专属协议或 driver。正式目标由 [D124](../../../../docs/decisions/D124-modern-virtio-boot-block.md)持有；C4 十一根和 M1 SYSTEM/normal 组成分别验收，旧 B console 切换不成为 M1 多 workspace/focus 门。

## 固定源码与消费者

以下行号来自固定 Git bytes；[源码清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-block-boundary-20261006-source-manifest.json)记录 blob、mode、bytes/SHA及读取时工作树逐字对照，不使用并行 profile/格式化 WIP。Atlas scoped closure此前只解析局部 `transfer→try_one/recycle_queue`、`try_one→enqueue/kick/reap`；缺失符号或 unresolved builtin 不作为全仓不存在证明。关键结论以物理源码为准。

| 接点 | 已确认事实 | 诊断含义与界限 |
|---|---|---|
| `service_pm.rs:1035–1051` / `3652–3655` | NORMAL从MM分配结果建立BLK W映射，并把同一原值写入GO；VERIFY J4也传分配值。NORMAL注释依赖driver错误后偏移；J4的“B不填”注释不描述当前NORMAL代码 | 保存实际GO及对应VM/G-stage/backing；不能仅据局部变量的`hpa`名字认定设备可见地址，也不应修改literal offset来补猜测 |
| `service_blk.rs:77–89` / `348–359` | 等GO magic后取payload raw64；driver ring VA为BLK W VA+0x10000，DMA值为GO+0x10000 | GO、ring本地VA、设备可见DMA、客户端copy-out HPA是不同观测量，不将同数值视为同一权威 |
| `service_blk.rs:362–369` | `ready_ok`已真时直接成功，不再读取当前设备STATUS/PFN | 本地缓存不能证明另一VM未改共享设备；仍需设备快照。没有把所有故障都归因为这个短路 |
| `virtio-blk/src/lib.rs:214–228` | 安装queue0/num16/align4/PFN，清本地avail/used idx及used_seen | PFN安装和本地idx归零不是旧请求已取消/排空的证明；本轮没有独立重新验证QEMU内部reset实现 |
| 同文件 `233–266` | 覆盖单一header/status，固定desc链0→1→2，avail head始终0 | 即使观察used.id=0，仍不能区分旧head0迟到与新head0；需要提交/退休时序、原VM及backing关联。观察len补形状，不能反向把modern长度合同施加给legacy |
| 同文件 `274–288` | `reap`只看used.idx与used_seen是否不同，然后读单一status byte；不消费used element id或pending请求事实。耗尽返回IoError | 分别记录poll耗尽、非OK状态及idx/head形状。原owned-memory模型已归LB13/LB14，本轮不重跑模型，也不宣称硬件内存顺序是本次唯一原因 |
| 同文件 `293–318` | PFN0后忽略setup结果；任何首次try_one错误均执行wrapping_add(0x02000000)并重装/重试。正常完成后下一笔也重装 | Err既不证明B身份，也不证明原DMA已停止；记录reset前后与新提交边界，保留原错误。不能以增加poll、retry或STATUS写入直接签收 |
| `service_blk.rs:393–449` | 2144“virtio I/O”日志只在transfer错误分支，已越过readiness/capacity/offset准入；copy-out只发生于成功分支 | 原日志不能区分设备非OK与轮询耗尽；没有证据时不把FAT解析、capacity或copy-out当本次故障源 |
| `hivebase/src/workspace.rs:245–247` / `404–434` | ws_switch校验目标存活/交互性并设置console foreground；set_foreground只保存id | 前台变更不授予独占物理block queue、不排空DMA，也不使后台停止运行。这里没有发现block移交提交点 |

## 下一轮隔离观察的最小范围

保留无插桩原二进制控制，按首次A→B与A→B→A→B分别执行；记录首次B加载原cmp、B cmp/HELLO、返回A cmp及第二次B cmp的每一步结果。只在必要的隔离service-blk工件加入诊断；source/ELF/磁盘/runner身份必须固定，失败与控制器终止均保存。

观察点限于原GO读取、enqueue/kick、reap的原完成或原Err出口，以及recycle_queue前后。每点关联执行VM、观察序号、sector/write、原GO、ring VA、真实DMA/backing、设备STATUS/PFN、avail/used idx、used_seen、used element id/len、status byte及offset_tried。观察序号只是harness证据，不授运行期权威。迟到观察须在reset/新enqueue/notify之前追踪原已发布请求并保持原Err，不将额外等待移入生产修复。时间仅记raw ticks，除非同次DTB timebase被独立核实。

若结果要求建立新的长期共享设备owner、DMA authority或queue退休机制，则按现有正式DEV/D130及C6/C7替代消费者闭环处理；该回归项目只固定故障与验收条件，不先创造另一套legacy架构。当前不能裁定具体模块均需修改。

## 归档核对与实际执行范围

[只读证据盘点](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-block-boundary-20261006-inventory.json)核对既有字节与记录，未执行旧`verify.py`、构建、Rust测试、QEMU或签名，也未复制磁盘。因果外层manifest的7项与bundle内99项全部bytes/SHA吻合；bundle为1461420 bytes，SHA-256 `030f22869ffd1b64301af861b987d6c5ba9357c47c1ae3fe6e4b674e6804c459`。40轮zip有89成员，内部manifest列88项（不含自身），全部核对；528455 bytes，SHA-256 `3afc723ab66e70ae27dbd2d77035045cd27bd69896b597eb6b0e4dcee6188011`。

原三次诊断runner均由控制器在错误后主动SIGTERM，RC143。40次nonrepro中controller各RC0、runner各143，观察范围是首次B shell后主动停止；不含往返、自然退出或完整生命周期。上述是旧执行记录的复核，不能记为本轮43次guest新运行。

只补审计/任务诊断要求，不勾选1.1–1.4，不修改产品源码、profile、债务baseline或并行草稿。登录、普通shell、Native应用以及真实 `/app`、`/deps` 仍由原C5纵向主链继续完成。
