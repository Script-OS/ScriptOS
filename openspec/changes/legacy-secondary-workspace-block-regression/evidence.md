# B workspace 块读取分流：当前观察

## 2026-10-05 重复运行

使用同一源码构建的 retained release boot/kernel/services/apps 与原 `run.sh interactive-debug` 隔离副本。控制器每轮删除旧 `boot.log`，等待 A shell 提示符及 B workspace 注册后再等待两秒，输入原 `ws switch 1`；只观察后续新日志中的扇区 2144 错误、B shell 或输入丢字节。每轮到达首次 B shell 后主动终止运行，因此这组运行不覆盖 A→B→A→B 往返，也不以终止返回码声称全生命周期完成。

40 次独立 QEMU 启动中，40 次均出现前台切换、B 的 `/bin` 35 命令填充完成及 `[B]sos:/>`，0 次出现 `read disk 1 block 2144 = InvalidArg`。每轮约 4.5–5.77 秒，无残留 QEMU。原脚本与隔离副本逐字节相同。控制器、40 份 guest 日志、40 份 runner 输出、构建产物摘要和逐文件哈希 manifest 在[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/legacy-secondary-workspace-block-regression/evidence/20261005-b-read-nonrepro.zip)；归档 528455 字节，SHA-256 `3afc723ab66e70ae27dbd2d77035045cd27bd69896b597eb6b0e4dcee6188011`，89 个成员逐一读回通过。

第一次批量尝试的控制器过早输入，使 UART 丢了 `ws` 的首字节；该轮未计入上述 40 次，原始 guest/runner 日志和结果也保存在证据包中。修正等待时序后才取得上述稳定结果。这些成功运行只能收窄故障的可重现性，不能区分旧 `virtio-blk::reap` 的轮询耗尽、非 OK 设备状态或队列/DMA 原因；任务 1.1–1.4 仍开放。不要把旧驱动第一次失败后加固定 `GUEST_OFFSET` 并重装队列的机制推断成已证实根因。

此前[HPA 布局完整 VERIFY 与 NORMAL 证据](../legacy-boot-image-hpa-overlap/evidence.md)也已覆盖 B shell、命令与 SRST；它们同样不解释早期扇区错误。[既有因果对照](../poc-to-target-cutover/reviews/20261004-secondary-block-causal-controls.md)用原二进制在 A→B→A→B 往返后复现 B block2144；恢复 device ready 仍失败，另一隔离观察见到 A 请求迟到完成后错误套用 B 偏移。当前 40 次首次切换成功不否定该复现，也不完成设备级根因裁定。正式 Native modern-only 数据面仍由原 C6/C7 验收，不由此 change 代签。
