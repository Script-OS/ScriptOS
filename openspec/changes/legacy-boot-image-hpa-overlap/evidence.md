# legacy boot image HPA overlap 证据

## 状态

布局修复已实施；当前 release 工件、布局回归、原 VERIFY 完整断言以及 NORMAL B shell/命令轮均已验证。本项布局收口完成。早期 H 编码越界已独立修复；B 扇区 2144 的间歇性根因仍由独立 change 追查，不能从本轮成功推断该故障永久消失。

## 修复前的可达冲突

原 A kernel ELF 可写 `PT_LOAD=[0x8509e000,0x855e5030)`，原 MM/IP loader HPA 分别为 `0x85200000`/`0x85400000`，均落在其中。B flat kernel 的 BSS 清零到 `0x875e5030`，原 B MM/IP 装载 HPA `0x87200000`/`0x87400000` 同样落在其中。原隔离 QEMU ELF loader 报 ROM region overlap；改用 flat kernel 绕过加载拒绝后，entry 清 BSS 导致两个服务 illegal-instruction。这些修复前 guest 现象来自隔离实验，详见本 change 的早期审计记录；正式源码工件的 ELF 交叠已经独立复核。

## 实施工件与区间

使用稳定 Rust 工具链、`--locked --offline --release --target riscv64gc-unknown-none-elf`，分别构建 boot、sos-kernel、sos-services 全部 bin、apps 全部 bin 和 HiveBase lib；宿主 fatimg 亦在独立 target 构建。Cargo 输出写到独立 `/tmp/scriptos-boot-layout-target` 和 `/tmp/scriptos-boot-fatimg-target`，不占用仓库共用 target。实际 `readelf -lW` 的 kernel 三个 `PT_LOAD` 为：

| p_paddr | FileSiz | MemSiz | 物理半开区间 |
| --- | --- | --- | --- |
| `0x85000000` | `0x85f12` | `0x85f12` | `[0x85000000,0x85085f12)` |
| `0x85086000` | `0x177f0` | `0x177f0` | `[0x85086000,0x8509d7f0)` |
| `0x8509e000` | `0x10f18` | `0x547030` | `[0x8509e000,0x855e5030)` |

`nm` 给出 `_bss_start=0x850af000`、`_bss_end=_stack_top=0x855e5030`。因此 A/B kernel footprint 分别止于 `0x855e5030`/`0x875e5030`，严格低于 MM pool 的 `0x85600000`/`0x87600000` 边界。新服务镜像的实际文件和 HPA：

| 镜像 | flat 大小 | HPA 半开区间 |
| --- | --- | --- |
| A MM | `0x3040` | `[0x8F600000,0x8F603040)` |
| A IP | `0x4bb0` | `[0x8F800000,0x8F804BB0)` |
| B MM | `0x3040` | `[0x8FA00000,0x8FA03040)` |
| B IP | `0x4bb0` | `[0x8FC00000,0x8FC04BB0)` |

`tests/check_boot_image_layout.py` 对正式 ELF 和 flat 服务镜像返回 `PASS: boot image layout is clear`。把旧 runner 装载地址喂给同一检查脚本返回 `FAIL: runner service HPA placement`；该负向证明 runner 地址漂移会被拒绝。kernel linker 另在 BSS 越过第三个 2 MiB 块时拒绝链接。

## retained QEMU guest

在隔离运行目录复制当前 `crates/boot/run.sh`，链接本轮正式构建的全部 release 工件及固件、fat-test，避免污染共用 target；QEMU 使用现有完整 loader 清单，不跳过服务镜像。

- 纯净 NORMAL：`verify-normal.sh` 返回 0，A MM/IP 均 boot，shell 执行 echo、ps、run hello、snapshot、caps、blktest、rollback、exit，SRST 正常关闭。该默认序列没有触发 B workspace。
- 显式 `ws switch 1`：B kernel 进入 VS、建立 Sv39，B MM/IP/store/blk 均 boot；故 B kernel/服务独立 HPA 映射和后续服务镜像装载可达。B 随后在读 `/disk/bin/cmp` 时出现 `service-blk: read disk 1 block 2144 = InvalidArg (virtio I/O)`，PM 报 `/bin fill READ ... err 9` 并 spin，未到 B shell。本轮已终止并回收 QEMU/helper；B 全生命周期验收仍待单独 virtio-blk/FAT 故障修复。
- VERIFY：A MM/IP 服务进入循环，G/J/W1/J4 完成；W1 的实际 `region coalesce` 三次均记录 `largest free 20 MiB @ 0x8e200000`，与新预留区吻合。H 的 service-net 启动、virtio-net 8 次字节精确回环及宿主 echo helper 完成。此后 `net_test.rs:171` 把 8 字节写入 `Message.payload[32..40]`，而 payload 长度为 32，guest panic；首次 runner 外层 watchdog 超时，最终工件重试在确认相同 panic 后主动停止。该结果编码越界与镜像 HPA 无关，独立拆项后才能重试全场景及 VERIFY 的 B 收口。

以上证明了原 ROM overlap 和服务入口覆盖已消除，不授予 H、B 数据面或完整 M1 验收。完整 guest 闭环的两个独立故障已经通知复审 agent 记录。

## 当前同源完整 guest 复验（2026-10-05）

在 `0315d9d7` 源码上重新构建 boot、kernel、全部 retained services/apps 和宿主 fatimg；隔离目录装配原 `run.sh`、固件、flat 镜像及 35 个 FAT `/bin` app。原 runner 脚本字节 SHA-256 `e51d7cae…` 与工作树相同，未修改输入、loader 地址或断言。当前真实 ELF 的 `PT_LOAD MemSiz`/BSS/stack 回归返回 `PASS: boot image layout is clear`：A/B kernel footprint 分别止于 `0x855e7010`/`0x875e7010`，MM/IP 仍位于各自 `0x8f600000`、`0x8f800000`、`0x8fa00000`、`0x8fc00000` 的不相交槽。

原 `sh run.sh`（VERIFY）**RC 0**，输出原完整“真实启动链验证通过”断言。日志的 H virtio 和 simulated 各有 8×1024B 字节精确收发，分别统计 8192B/8192B，`H OK`；W1 lifecycle 真实回收后 `W1 OK`；B workspace 的 kernel/MM/IP、shell 提示符和双 workspace SRST 收口后 `F2 OK`。无 H payload panic、扇区 2144 I/O 错误或本轮 QEMU/echo helper 残留。完整 runner stdout、guest log、echo log、实际 QEMU argv、当前 54 份镜像大小/哈希及布局检查在[VERIFY 收据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/legacy-boot-image-hpa-overlap/evidence/20261005-verify-guest.zip)；归档 139724B，SHA-256 `55e1e379d757184198743eae263a68966a42b47280814657278cb3c33d3f525b`，内嵌七文件 manifest 已逐件读回。

同源[原 NORMAL 完整轮](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/legacy-normal-harness-process-ownership/evidence/20261005-normal-guest.zip)在第二次尝试 **RC 0**：A→B 切换后 B shell 实际执行 `echo`、`ls`、`mkdir`、`run hello`、`ws list`、`run crash`、再次 `ls`，再回 A 并双 `exit`。B shell 出现意味着这轮 `/bin` 填充已越过早期 `/disk/bin/cmp` 扇区 2144 失败点；B 命令从原 FAT `/bin` 路径被执行，原 NORMAL 断言全过。第一轮因 UART 丢 `grep` 首字节失败，原驱动没有放宽断言。两轮未复现旧扇区错误，但不能由此裁定其设备级根因；[独立块读取 change](../legacy-secondary-workspace-block-regression/proposal.md)继续开放。两份 guest 收据共同关闭本项 HPA 放置回归，不授 formal Native C5 登录、`/app`/`/deps` 或全故障矩阵结论。
