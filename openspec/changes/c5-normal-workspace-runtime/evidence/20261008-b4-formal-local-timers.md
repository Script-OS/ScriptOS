# B4 原 formal local 定时器状态与接线前置

## 范围

父提交 `1d8120d76040402067f344ec6bd45aa8cf0e91c2`。本片推进原 B4 执行容器所需定时器机制；完整 B3/B4、NORMAL activation、双 kernel RPC 和 M1 仍开放。

原 `KernelBootstrapExecutionRecord` 的 512B `BootKernelTrapFrame` 使用原尾部余量保存 `timer_deadline`（0x1e8）和 `saved_hvip`（0x1f0），既有字段 offset/align/总尺寸保持断言。TIME/STIP 经原 `BootPrivateHandoffOwner` 核当前 local 的 source/aperture/G-stage/execution provenance 与 exact frame pointer，再修改原 record；physical comparator 从原两 local slots 中的 Entered records 选最早 deadline。未进入的 Published、Unpublished 和 Quarantined 不参与；MAX 为 disable，未到期/spurious STIP 不改变该 record。

实际汇编 trap 保存 pending，resume 只恢复本 profile 的 VSTIP/VSEIP（0x440），保留无关 live bits。Device 成功返回捕获实际 ACK/stop 清除后的 HVIP，避免恢复旧 VSEIP。handler 只在 dispatch 前短借用 frame 复制事实，dispatch 返回后再借用回复；不把嵌入 frame 的 Rust 引用跨原 containing-owner dispatch。private/device/fence 的 continuation 在效果前核 overflow，原 6/8-word reply extent 保持。

没有发布 NORMAL、切换 VM、增加 transport/Invocation/custody owner、改 source terminal、增加资源 profile 或引入 legacy GuestContext。未来 stopped/retired peer、完整 VS CSR、物理 IRQ route 与两 VM timer runtime 沿 4.1.2/4.1.3 验收。

## 实际门

归档：[20261008-b4-formal-local-timers.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261008-b4-formal-local-timers.tar.xz)。

外部证据根：`/tmp/scriptos-b4-formal-timer-evidence-20261008`。归档保留最终 source626、额外 final-owned4、父提交四文件、实际制品/输入/dep-info、命令/收据、宿主二进制、GDB脚本与事件、失败尝试及独立 review。

| 门 | 结果与边界 |
|---|---|
| `timer-host-final-v4` | 实际 rustc 编译及执行 13/0；9 个当前 timer/frame 测试逐字提取，另4个保留 receipt data controls。包含 same-root peer VMID/wrong-hart、TIME 拒绝/continuation、两个独立 frame 到期、MAX/rearm、pending mask及 Device ACK 的6/8字回复。没有 Installed composite owner 宿主运行或双 VM。 |
| `actual-final-v3` | 原 `crates/boot/build-m1-machine.py` 唯一 provisioning 入口20次实际调用，RC0，145.797012875s；626个实际源码输入前后精确一致。九/四根、两 actual kernels、签名 source/完整 Manifest 与 actual HiveBase ELF 均由原 producer 绑定。离线 `runtime_admission:false` 是 producer 的范围声明。 |
| `hs-stack-final-v3` | 原实际 ELF 门RC0；汇编与手工更新的11条新增保存/恢复指令完全相同，128KiB HS 栈不放宽；最深路径123552B。 |
| `system9-final-v2` | 原未经修改的 SYSTEM Ready observer RC0/PASS，119.956098250s；实际21事件：placement、九 canonical Ready 请求/原frame Success回复、额外真实 restore、finish。角色1,2,3,4,5,6,7,8,11；输入稳定、无timeout、QEMU cleanup RC0。是现有 SYSTEM 启动回归证据。 |
| `system9-and-timer-observer-v1` | 附加只读 HS timer hardware breakpoints；实际九 Ready成功回复与后续restore已观到，但 timer-events 文件0B。147.941810459s，GDB RC0，driver RC1/FAIL，原因是 `missing completed actual TIME/STIP observations`；输入稳定、无timeout、QEMU cleanup RC0。没有把空 trace 计为 timer 通过。 |

初始 Homebrew rustc 未找到 RV64 core 的 build-v1、6/8-word arm 类型不一致的 build-v2、旧 receipt fixture 缺 `local_exports` 的 host-v1均保全。actual-v1/v2是格式整理前的成功制品；递归 rustfmt 对相邻 identity test 的格式变更已恢复，最终 source/v3 不包含该改动。

## 观测限制与后续门

附加 observer 在 `_restore_formal_boot_kernel` 入口读取 CSR/frame：这最多观察 Rust timer commit，不能把它解释为该入口之后的 masked assembly restore 已执行；后者当前由 source 与实际 ELF strict contract 证明。此次没有 TIME/STIP 事件，其 timer 分支没有得到 guest 验证。

独立审阅还发现附加 observer 对 spurious STIP 的过强断言：Sstc 比较变化到 STIP 可有延迟，因此合法 spurious STIP 需保留原 logical deadline/pending/PC/registers。产品 `expire_timer` 已只处理非MAX且真正到期的 deadline；未来观测工具必须区分到期与 spurious，并处理 handler 采样和 restore 采样之间的时间边界，不能仅凭较晚的时间判定 handler 错误。这是工具验收债务，不是此次空 trace 观察到的产品故障。参见 [RISC-V Sstc 12.1.1](https://docs.riscv.org/reference/isa/v20250508/priv/sstc.html)。

本片不证明 actual TIME/STIP、NORMAL、CryptoReady、Installed ledger、最大 Catalog/history workload、资源退款、普通 app 余量、登录/shell或完整 M1。
