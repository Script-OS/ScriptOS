# A/B 块读取的独立 QEMU 追查（2026-10-04）

接续[原8项静态分流](20261004-secondary-workspace-block.md)，沿原[OpenSpec 项目](../../legacy-secondary-workspace-block-regression/proposal.md) task1.1/1.2补实际观察。没有修改仓库产品实现、原任务勾选或正式合同。原报告与证据仍保持历史；本轮核实两项旧驱动问题，但没有裁定原B扇区2144失败的完整因果，也没有签署修复完成。

从已提交 `8a3beea147d0fc57020dc5240148b24ad7809258` 的 `git archive` 冻结626份构建输入；隔离 target 的 boot、kernel、全部service、全部app、host fatimg 五条构建均成功，55个可执行工件已保全。这包含未在NORMAL消费的bin，不能称55个程序都已运行。固件复用现有字节，未重建或签名。QEMU实报11.1.1；只有隔离runner改用19014私有端口，随后加宿主wait-status输出。没有复制并行H/DMA/runner实现。

| ID | Task/spec接点 | 本轮事实与限度 |
|---|---|---|
| BL01 | 1.1 构建来源 | 原源在构建前冻结，五条独立构建RC0；toolchain/registry/stdlib完整字节未冻结，QEMU实际argv未另行捕获，保全的是runner参数构造源码及日志。 |
| BL02 | 1.1 首次A→B | baseline出现A提示符、执行switch1、B完成35命令填充并进入shell；随后宿主TERM，runner143。只是启动观察，不能称NORMAL全链通过。 |
| BL03 | 观察harness边界 | control-lifecycle读到了上轮残留boot.log而过早注入，排除为有效A→B验收。修正为启动前删除专属日志；保全被排除运行，不悄悄移除失败。 |
| BL04 | 1.1 有效往返 | lifecycle-fresh中B cmp /bin/cmp /disk/bin/cmp得到identical，run hello打印HELLO；切回A再cmp时disk1 block2143报virtio I/O，app返回Store。故障并不限于B启动，也未复现原2144这一确切位置。 |
| BL05 | 生命周期出口 | 原计划后续switch1/再次B cmp/exit未执行；本轮五个runner均因宿主观察收口返回143，没有自然QEMU终态或双SRST通过证据。 |
| BL06 | 1.1 诊断来源 | 原55工件归档读回后，只重编隔离service-blk及其driver。首次诊断构建因新增观察调用不存在的dma_read32而E0425，修正为界内volatile u32读取后RC0；这是harness缺陷，不是产品缺陷。 |
| BL07 | 失败分类 | diagnostic-lifecycle与diagnostic-fresh均在A提示符之前分别block2048/2528失败；两次尝试code=1（poll耗尽）、avail.idx=1、used.idx=0、status-byte=0xff。没有观察到设备写回非OK。额外状态/MMIO读取改变时序，不与原工件混为同一运行。 |
| BL08 | GO及地址 | 两诊断A均GO W_GPA=0x85800000、DMA_VA=0x40410000、原DMA_GPA=0x85810000。原transfer首次错误触发+0x02000000，重试DMA/PFN变为0x87810000/0x87810，即A也套用B偏移。这是实际A路径观察，不是猜测B地址错误。 |
| BL09 | LB17重置合同 | 原recycle_queue写PFN0再setup_queue，未重新建立device status/ready。诊断失败时REG_STATUS=0。QEMU同版本标签源中PFN0调用soft_reset而非只清queue；virtio_reset清status。确认原“只重装队列”假设错误，不将status0单独断言为这次超时的充分原因。 |
| BL10 | 1.2 因果与范围 | 原固定offset猜测和PFN重装已归LB17/C6 J3→C7 K1；本轮不另建重复legacy升级项目。原B2144唯一因果、共享queue的跨workspace序列、poll时限和完成归属仍需owner决定最小消费者修复或退役替代；不得增加无证据重试/加长poll掩盖。 |
| BL11 | 修复汇合 | 静态复核1d14d071的wait修复和c3810d8a的32-byte H codec，原任务各4/4。wait的3定向/8原host测试、H的28host/RV64及两轮guest是实施收据，Root未重跑。H收据中的一次J IPC pool exhausted、另一次D1 checker缺增长行，以及peer随后报告的H metric assert前缀交织仍是三个独立待定位观察，未并入H/assembler或本次B根因；消息出处已单独保全。 |
| BL12 | 正式用户闭环 | D124正式modern-only、原C5/M1登录→shell→普通应用与/app/deps承接不变。B旧cmp/hello成功不是typed Action/StartCommit、正式namespace或登录验收。原B项目4项仍待完成。 |

源和原工件、两种driver字节、所有五轮日志/实际退出/注入事件、被排除案例、构建失败与修正均见[证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/secondary-workspace-block-live-20261004/manifest.json)。两诊断运行一轮旧harness未在A错误时提前停止而到150s观察deadline；另一轮修正错误观察条件后收口，均为外部终止。各轮harness完整版本没有在运行前逐版冻结；保全最终可复用脚本和变动记录，不声称其历史字节逐版精确。

QEMU的legacy PFN0调用设备soft reset，status读直接返回device status；reset清status。这一静态合同由同版本官方[virtio-mmio.c](https://raw.githubusercontent.com/qemu/qemu/v11.1.1/hw/virtio/virtio-mmio.c)和[virtio.c](https://raw.githubusercontent.com/qemu/qemu/v11.1.1/hw/virtio/virtio.c)核实。官方tag与运行版本号相同，不证明Homebrew二进制的构建字节完全相同，也不能据此把实际超时单因归于reset。

诊断fresh的event仍沿用旧文案“after switch”，但没有stdin注入、没有A/B提示符；分类依据原boot.log与0条命令，不能把event标签当成切换事实。
