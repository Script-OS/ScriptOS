# C3：普通 Terminal 字节消费者（部分实施）

## 当前接线

- 新增 `shared::terminal_service`、`terminal_runtime` 和普通 `scriptos-terminal` Entry；五槽为 ProcessSelf、Namespace、Clock、RX ByteSource、TX ByteSink。复用原 Byte codec、WaitMany、NodeReady；固定提示按实际接受字节推进，输入读取后 scrub。
- 原 Assembler 从同一 checked Assembly 的实际 Ready UART 节点、明确 Requires 依赖中一次取走已保留 peers，交给原 StartedOrdinary，再由原 PM Move 转移。未创建第二套 channel、owner 或 Runtime 标识。
- 原 collector 消费 Terminal exact tuple；PM 原 dispatch-key discriminator10 固定 StartPermit、Namespace、RX、TX 四个 Move。Clock 仍由原 kernel owner 生成。
- 原唯一 machine producer 增加 Terminal notes、真实 RV64 ELF、签名包三次调用；完整 source 为六包、五个普通实例。Terminal 节点 Requires UART。独立 owner 声明按 checked source 对齐1536页、5 Process/Thread、64 handles；子项仍为原256页/16 handles上限。

初始C3字节消费者切片只承载可信固定提示和清空输入。普通 NodeReady 不表示 InteractiveGateReady；后续 collector/provider 源码接线与当前未验收事项见文末更新。

## 实际生产事实

- gen142 原 producer 已完成 Terminal ELF（49960B）及签名包；root-profiles 因旧精确 source 批准值拒绝。使用原 `derive-service-inputs` 从六个实际签名包派生。证据 `/tmp/scriptos-m1-terminal-gen142-output/approval-facts.json`，派生字节 `/tmp/scriptos-m1-terminal-gen142-derived`。
- Source3704B，ObjectId `3b1b0b4df7df6b7784511b7aff4a64fa8d3880e389e907c4afa7551ce28c5ad7`；complete selection `c66b526ce5af16f7bd15f6b07ed2221129acf517814145657ef2153dca09e8fd`。
- Catalog634B，ObjectId `7c21cf196ea71dab0c04dab4efbe86b13d34c4c9e51bc58525208384443ff7d7`，commitment `c27092ef9454ad58565787654d4154e28ab32992f968dceac6c48335e9b8d74b`。机器只批准这些精确值并保存实际 catalog 字节。
- gen143 的实际 selection 与 gen142 逐字节相同；独立机器 owner 资源声明仍为旧四实例，原门继续拒绝。根已将该声明对齐上述 checked source，开始 gen144 完整 producer。保留这次拒绝，不将它记为通过。
- 当前 ELF/签名包不代签 Native 普通调用栈或完整 Guest。gen144 完整 Native/Guest 尚待；UART→Terminal 实际 Move、受控输出和 NodeReady 必须继续沿原运行链验证。未另建缺真实 Terminal source 的测试叶或绕过 production plan guard。

## 后续主链

实际输入/认证代码已接入；接下来的 Guest 验收须验证原epoch ingress清空、真实交互门与会话交接，不给旧队列字节贴新attempt。C2、C3、C4和M1保持开放。


## gen144 完整 producer

原producer34调用RC0，source snapshot全部一致，13根Native静态栈门PASS。原raw134217728B，SHA-256 `4bcfd217c6d8aabe0583fceaffbd99252c4380bd1cd559e3471a91a31ff951ab`。工件 `/tmp/scriptos-m1-terminal-gen144-output`，日志 `/tmp/scriptos-m1-terminal-gen144-producer.log`。

Guest `/tmp/scriptos-m1-terminal-gen144-guest` 继续实际运行。观察器只在SYSTEM Ready9实际Success/PC+4后启用UART/Terminal普通IO观察点，NORMAL Ready4后关闭已完成的peer日志入口；减少无consumer阶段的全局GDB停顿，保留所有root Ready与失败终态。NodeReady与banner只从实际Native返回读取，不写guest状态，也不据此产生交互门事实。尚无Guest成功结论。


## 分开处理的既有恢复缺口

原 Root Assembler 遇到 factory/PM 未知结果或内部 owner 失败仍 fail-stop；本片保留原 StartedOrdinary/Invocation custody，不猜测退款、不重建 channel 或二次 Start。Terminal 失败后保留 Foundation 健康的恢复 consumer 归原 BP4，仍需单独贯通，不能用本片 NodeReady 成功关闭该项。


## gen144 Guest：SYSTEM9已达，Source Begin阻断

- NORMAL4于267.364s、SYSTEM9于1006.627s实际Ready返回Success，PC+4且a1..3清零。SYSTEM9 digest `fa628bcae8e43d1a6fd2cad6adc0194eaf58ce4869dc7a5b46e3d5c7156a7308`。这轮已完整越过SYSTEM包/source检查、Assembly/初始配置持久化；未启动先前暂存的四阶段诊断。
- 1226.680s捕获SYSTEM Native fatal（cause2/value0），pc `0xb820b0e4`、gp `0xb8198800`、ra `0xb8206e5c`。尚无UART DeviceMap或Terminal成功事件。保留原盘、全部events及扩展512B kernel栈快照。
- 枚举实际ELF而非凭gp判角色：MM base为`0xb8198000`时，pc相对`0x730e4`是内联entry_contract_failure，ra相对`0x6ee5c`是`exchange_source_operation`返回；s3=1/Source Begin、s0=18/s9=18<<32、a0=1/a1=0x60000精确匹配MM SourceFactory错误分支（memory-manager.rs496–505）。不是已证明的allocator重入或Assembler fail。
- 内核返回AlreadyCompleted18仍有两个需实际区分的原owner出口：Source Invocation已终态（production_runtime_source.rs319），或同Creation已Closing/PhysicallyClosed（objects_sealed.rs310）。未泛改recoverable_memory_control_status、未把18当成成功，正沿同一工件做一次定点复现。


## 2026-10-24：trusted collector/provider 源码接线

`terminal_runtime::TrustedInputCollector` 现由 `terminal_interactive::run` 的单字节 UART 消费循环调用；enroll/login 输入分别进入既有 `submit_enrollment`/`submit_verify`，Verify 成功后走 Identity admission Evaluate/Consume，再把一次性 admission key交给 Terminal `Seat`。输入字节与collector字段按原实现擦除。`terminal_session`、`terminal_client` 与 `shared::terminal_service` 提供 typed PrepareDetached/Attach/ReadInput/WriteOutput/PollControl/Close 路径；NORMAL Assembler 源码现已调用该 client，见 import_user_shell/relay_user_seat。普通 `NodeReady` 不等于 `InteractiveGateReady`，没有 ABI32 Guest 正向证据；本次更新不关闭C3/C4或M1验收。

采集器定向Host用例1 PASS，状态 `/tmp/scriptos-m1-c3-input-collector-status.json`。Terminal collector/provider 与 Assembler user-seat consumer 均已进入源码；仍需并入最终ABI32 signed producer，并在保留原门的Guest中验证真实输入、Enroll/Verify、admission、shell attach、已知RX和退出重登。
