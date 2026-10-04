# 保留 B workspace 的块读取故障独立收口

## Why

`f571914b` 的[实施收据](../legacy-boot-image-hpa-overlap/evidence.md)记录：A NORMAL 已退出0，显式`ws switch 1`后B kernel/MM/IP/store/blk均启动，随后`service-blk: read disk 1 block 2144 = InvalidArg (virtio I/O)`，PM在`/disk/bin/cmp`填充时报err9并spin，B未进入shell。镜像重叠已解除，不能把这个后续数据面失败继续并入HPA修复。

静态检查确认该日志来自`handle_disk1_read`对`transfer`错误的映射，不是其capacity、offset或copy-out拒绝；但driver将轮询耗尽与设备非OK状态均合并为IoError，单条错误收据无法确认具体根因。审计时peer临时原日志/运行目录已清理，最初仅转引已提交收据；随后[独立因果对照](../poc-to-target-cutover/reviews/20261004-secondary-block-causal-controls.md)在A→B→A→B往返后重现了2144错误。当前源码的40轮独立首次A→B观察均到达B shell，未复现该故障；两组运行条件不同，原故障仍不能判定为已修复。见[分流复核](../poc-to-target-cutover/reviews/20261004-secondary-workspace-block.md)及[当前观察](evidence.md)。

## What Changes

恢复保留B读盘失败的可复现观察，按实际请求/queue/DMA/设备状态确认根因后，限定修复已有消费者或将明确已退役的机制债务归原C6/C7替代验收。先核完整地址与完成来源，禁止凭IoError猜测再加固定offset、重试或延长循环来掩盖失败。若根因允许在原消费者内闭环，修复范围和回归应由同一收据明确固定。

## Capabilities

`skip_specs: true`。独立处理保留回归阻塞，不定义新Block ABI、FAT协议或B专属driver。D124的modern-only正式路径与C6 J3/C7 K1退役归属不变；本项不建立legacy兼容升级工程。

## Impact

诊断候选限于原`service_blk`、`virtio-blk`、PM传参、FAT请求及A/B运行接点；当前未裁定这些模块都需要修改。H结果越界、DMA保存、HPA布局已分别处理。四项任务仍未关闭；本次无故障重现，不把A旧shell或B服务启动当成正式登录、`/app`/`/deps`验收。
