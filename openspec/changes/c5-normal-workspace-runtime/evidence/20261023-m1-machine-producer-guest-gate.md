# M1 当前源机器生产与 guest 门（2026-10-23）

签名 ordinary service package 更新后，独立机器批准中的源 ObjectId、Catalog ObjectId 与 Catalog commitment 已过期。用 `build-m1-machine derive-service-inputs` 从当前冻结输入导出 2162 字节 selection 和 414 字节 Catalog，并同步更新 `machines/qemu-virt-m1-c3.rs` 与 `machines/qemu-virt-m1-catalog.bin`。当前 selection ObjectId 为 `df8f36f2017c9f77ce9949ba152959916cd0f052d0879459de2bfb45799e3f93`，Catalog ObjectId 为 `9d2c4a695451a8e3c68000122dc23b64ecbf07bf99836e2309e5fdc95302e921`。独立 `build-m1-machine root-profiles` 使用导出的同一输入通过；旧 seed 因源批准过期，正式 producer 改用当前生成的 initial blueprint。

完整 `crates/boot/build-m1-machine.py` 生产器（generation sequence 101）通过 28 个调用，包含 SYSTEM9、NORMAL4、双 kernel、签名 raw、HiveBase 与 native-stack proof。`/tmp/scriptos-m1-b3-source-20261023b-output/completed.json` 的 `source_inputs_unchanged=true`，raw SHA-256 为 `79034aff79a096e5b474c8a2ad4f2f589c0dc22c4324290bf221a4719c3201f3`；`native-stack-proof/receipt.json` 为 PASS。`git diff --check` 与本 change 的 strict OpenSpec 校验通过。

首次真实 guest 门失败。对上述产物运行 `crates/boot/verify-formal-m1-system-qemu.py`（RustSBI Prototyper、QEMU RV64、600 秒）只观察到 kernel placement；`/tmp/scriptos-m1-b3-source-20261023b-system9-guest/receipt.json` 为 `FAIL/timed_out`。逐段 guest 标记定位到 `capture_bulk_window_profiles`：NORMAL Assembler 的两个签名 profile 使用 `M1SystemEndpointClient`，原本地 MM 导入流却要求每个 profile 都有本地 provider AddressSpace。修复为只把本地 `EndpointClient` profile 投影到现有 MM 导入记录；跨 workspace profile 仍保留于签名 source 和初始 handle，导入窗口预留仍按全部 profile 取上界。

修复后的第一次完整 producer（generation 111）28 个调用通过；实际 guest 越过原导入点，但 HiveBase 拒绝 `LocalWorkspaceChannelReceive`（private function 5）。guest frame 显示 NORMAL workspace 调用了只属于 SYSTEM 接收端的门。原 `formal_resumable_idle_arm_rust` 对两个 workspace 都调用 `progress_formal_local_workspace_request`，后者无条件进入接收 doorbell；在该入口按当前已发布 source identity 只让 SYSTEM 轮询请求。诊断标记均已撤回。

最终 `crates/boot/build-m1-machine.py`（generation 112）28 个调用通过，包含 SYSTEM9、NORMAL4、双 kernel、签名 raw、HiveBase 和 native-stack proof；`/tmp/scriptos-m1-system-receive-role-20261023-output/completed.json` 记录 `source_inputs_unchanged=true`。同一产物的正式 `/tmp/scriptos-m1-system-receive-role-20261023-system9-guest/receipt.json` 为 `PASS`、`timed_out=false`、`inputs_stable=true`，耗时 596.48 秒；21 个事件含九个 canonical Ready 请求及成功回复、`post_nine_restore` 和 `finish`。这是 SYSTEM9 启动与恢复门的实际通过，不证明 NORMAL4 Ready、双侧 RPC、bulk copy、资源最大值或完整 M1。

对同一 generation 112 产物追加只读 NORMAL GDB 探针：首次真实 NORMAL trap 的 workspace 为 `0x100000001`，`scause=10`，PC 对应 NORMAL kernel 的 private exchange `ecall`。随后按该 kernel ELF 的 `FORMAL_RUNTIME_STORAGE`/`FORMAL_CURRENT_CONTEXT_OFFSET_ANCHOR`、Ready/restore 符号和 machine manifest 的 NORMAL 四个 digest 观察到 PM、MM、Audit 三个 canonical Ready 请求及状态 0 回复，原 frame 的 PC 各前进 4。第四根未 Ready；`formal_handle_ready_failed` 收到状态 22（`WrongState`），其失败摘要 `5110bf80…63eb4cb` 与 Assembler 原 `ScriptOS Assembler Failure v1\0` 编码的 `Stage::Memory=4, status=22` 完全一致。`assembler.rs` 在该阶段先调用 `assembler_runtime::acquire_windows` 获取 Package/Raw 两个 bulk Buffer；当前 NORMAL 的 peer profiles 未进入本地 MM 导入记录与 MemoryControl journal，MM 无法给这两个签名 profile 发布 Buffer。探针的脚本、事件及纯检查收据保留于 `/tmp/scriptos-m1-normal-probe-20261023/`，只读运行副本已删除。这是故障定位证据，尚非正式 NORMAL4 Ready gate，也未证明后续 peer copy。

随后把全部已验证 profile 从同一 source transaction 送进原 MemoryControl Prepared journal：local profile 继续取本地 MM 导入记录，peer profile 直接取签名 profile、原 root digest 与精确 initial Endpoint 对象；MemoryControl mint 的数量改为全量 profile 数，本地 MM 导入数量仍只计 local。`cargo check -p sos-kernel --features formal-m1 --lib` 通过。generation 113 的完整 producer 28 个调用成功，`/tmp/scriptos-m1-peer-profile-stage-20261023-output/completed.json` 的 `source_inputs_unchanged=true`，native stack proof 为 PASS。该产物的只读 NORMAL 探针再次观察到 PM/MM/Audit 三个 Ready 成功，Assembler 仍以同一 `Stage::Memory=4, WrongState=22` 摘要失败；探针事件、实际 ELF 符号脚本及检查收据在 `/tmp/scriptos-m1-peer-profile-stage-20261023-normal-probe/`。这一步保留了 peer 签名策略的运行期 owner，但 MM 还没有 peer Buffer 发布分支，不能算 3.1.13 或 NORMAL4 Ready 完成。2.2 GiB 的本次 Cargo target 与 128 MiB 运行副本已清理。

接续的源端窗口发布实现沿原 MemoryControl op6 增加 c4-only 零 provider 字段形状。NORMAL MM 在本地导入表缺 profile 时，只从当前已认证 caller 与原 root layout 取得 owner Process/AddressSpace，交由 MemoryControl 联合完整签名 profile 与 exact 初始 peer Endpoint 判断；内核发布无本地 provider mapping/reservation 的 `PeerBulk` Buffer，原 MM exact Delegate 回执核对同一源端窗口、grant 和一次性 profile 消费。未启用 c4 的 ready-reporter ELF 与 generation 113 逐字 SHA-256 相同。gen115 构建至双 kernel、签名 raw、HiveBase 均通过；Native Stack/SP 初次仅因 `mm_registry.rs` 的原源码指纹门过期而停下。审查新增的固定 root/layout lookup 与 MM 直连调用后更新两个 MM 文件指纹，独立对 gen115 原产物重跑同一 Native Stack/SP 门得到 PASS，保留 `/tmp/scriptos-m1-peer-buffer-c4-20261023-proof-recheck/`。

对 gen115 签名 raw 的只读 NORMAL GDB 探针在 `/tmp/scriptos-m1-peer-buffer-c4-20261023-normal-probe/`：PM/MM/Audit 三根仍 canonical Ready status 0；Assembler ReadyFailed 的摘要 `f71614f1…c2460faa35` 与原失败编码的 `Stage::Recover=6, WrongState=22` 精确匹配，已越过原 `Stage::Memory=4` 的两个 peer Buffer 获取点。该只读探针不证明 Buffer 数据复制、RawStore 恢复、NORMAL 第四根 Ready 或完整生产器 PASS。运行副本和本轮 Cargo target 已清理；原始 gen115 output、独立 stack proof 与探针事件保留。

为了复核 gen115 的完整生产门，在同一输出和 target 绝对路径重建，源码清单、两 kernel 与全部 service ELF 均保持原身份，`assemble-source` 和 `hivebase-m1` 成功。生产器末尾的 Stack/SP 证明器拒绝了原 producer 合法保留的三份外部 initial Blueprint 原件：producer 要求原件位于 output 外，并同时把逐字副本纳入 `inputs/initial-blueprint`，但证明器误要求所有 retained binding 都在 output 内。证明器现只为这三份有同一 staged fact 的原件开口，其余外部 binding 仍拒绝；对本轮 `/tmp/scriptos-m1-peer-buffer-c4-20261023-output` 实际产物独立重跑得到 `/tmp/scriptos-m1-peer-buffer-c4-20261023-stack-recheck/receipt.json`：`PASS`、`inputs_stable=true`、13 根。完整 producer 包装仍记录失败，不能把这次独立复核写成完整 producer PASS。原 gen115 output 已移至 `/tmp/scriptos-m1-peer-buffer-c4-20261023-original-output`；本轮 2.2 GiB Cargo target 已清理。

后续 gen122、gen123 完整机器 producer 都通过，`completed.json` 记录输入稳定，Native Stack/SP 门各为 PASS、13 根。gen122 的正式 SYSTEM9 guest 在 600 秒门内只完成八根 Ready，超时；同产物 NORMAL 探针仍见 PM/MM/Audit Ready，Assembler 在 `Stage::Recover=6, WrongState=22` 失败。gen123 在 ordinary Ready 后即时刷新本地 binding，producer 仍通过，但 NORMAL 仍在同一阶段失败。两轮结果都不构成 NORMAL4 或完整 M1 验收。

gen123 的只读 GDB 逐层复核显示：NORMAL Assembler 首次 RawStore `DescribeSession` 的原 Start 返回 `WouldBlock=10`，descriptor Close 已完成；SYSTEM 当前 Endpoint 可生成 RawStore 与 Package 广告，且其 Ready 后发送的 binding 请求带有正确 export ID。初版在 `ecall` 后立即读取 work page 的观测点早于 mailbox 回复复制，不能用来判断 HS 回复；移到复制完成后的 NORMAL 回复页，两个 peer export ID 仍为零。HS 保存点探针在 NORMAL 失败前只见初始化阶段的 binding 请求，未见 SYSTEM RawStore/Package Ready 后的保存。故本轮失败是 NORMAL Assembler 先于 SYSTEM provider 发布发起 Raw Start，原同步 Recover 把合法未启动的 `WouldBlock` 当作启动失败。

在原 `assembler_raw::recover_with` 的单一 Raw 调用闭包中，只对 `StartRefused(WouldBlock)` 在同一个已检查绝对截止时间内等待并重试；已创建 Invocation、未知结果与非 canonical 拒绝不进入重试。最初的 Yield 版本通过相关 host 测试，但 gen125 NORMAL 探针只见前三根 Ready。Yield 只提供本 VM 内的调度机会，因此改为原 `SleepUntil` 与既有 idle 间隔，并把 wake 截到原绝对期限。新增用例核已拒绝 Start→descriptor Close→Sleep→同请求重试；当前完整特性组合的 `assembler_raw::tests` 32 项通过。

代码变化使 ordinary service source/Catalog 身份更新；gen124 producer 的独立 pre-ELF 对账拒绝旧 machine 批准值，随后从其实际 inputs 用原 `derive-service-inputs` 更新 source ObjectId、Selection ID、Catalog ObjectId/commitment 与 catalog bytes。gen125、gen126 均由原 producer 重新 seed，完整 `build-m1-machine.py` 通过，两份 `completed.json` 输入稳定，Native Stack/SP 各为 PASS、13 根。gen126 的只读 binding 探针在 SYSTEM 第八根 Ready 后看到 NORMAL 回复页 status=2、Package export_id=1、Raw export_id=2；这两个数是导出 ID，不是 provider 状态。它证明两项 peer 广告已到达 NORMAL，尚不证明请求或终态交付。NORMAL 第四根与完整 M1 继续开放。

gen126 的后续 900 秒探针捕获 SYSTEM 九个 Ready 请求，NORMAL 仍只有前三个，未到第四根或 ReadyFailed。源码复核发现两个成功 Submit 只暂存字节；没有通知对端，idle 才执行的 request/terminal poll 可能一直等到较长的本地 Wait 期限。沿原 execution record 补 VSSIP 提示和 peer handoff：先写当前调用回复/continuation，再标记并恢复精确 peer frame；WouldBlock 不通知。保存/恢复掩码同步为 `0x444`，SSIE 只在 M1 resumable idle 开启，cause1 清 hint 后重走原 poll，不改 WaitCore deadline 或注入提前 VSTIP。

gen127 完整 producer 通过，`/tmp/scriptos-m1-channel-notify-gen127-output/completed.json` 的 `source_inputs_unchanged=true`，Native Stack/SP 为 PASS、13 根、输入稳定。原 HS assembly contract 只同步两个 pending mask 的立即数，不改栈门。SoS idle mask 测试及两个原 resumable idle 测试通过；静态对抗复核覆盖成功/拒绝 handoff、精确 frame provenance、逐 VM pending 位及 SSIE 作用域。该产物的双侧探针核到 NORMAL 前三根、SYSTEM 前八根 Ready 成功，原 frame PC 各前进4、回复无残留；随后捕获 SYSTEM `submit_local_workspace_terminal`，紧接着 NORMAL `formal_handle_ready_failed`。此探针保留于 `/tmp/scriptos-m1-channel-notify-gen127-guest/`，未捕获该次失败摘要，不能判断 Assembler 的具体阶段。这证明终态已使 NORMAL 继续执行，尚未完成第四根 Ready。

同轮 timer 复核发现原 `TIME(MAX)` 确认仍无条件切走当前 VM；双侧到期后两个虚拟 deadline 均为 MAX 时，也会失去后续物理切换机会。原 timer owner 现将物理 comparator 取最早 guest deadline 与500000 tick调度间隔的较小值，只有实际到期的 guest timer 才置 VSTIP；`TIME(MAX)` 留当前 VM 消费唤醒，其后物理 STIP 继续轮转。没有额外 timer owner 或 guest deadline。只修确认与 due 选择的 gen128 中间构建已主动停止，未记成功。gen129 重新完整生产并追加失败摘要/停止寄存器观测；M1继续开放。本轮 gen126/127 已停止 guest 的 raw 副本和 gen126/127/128 Cargo target 已清理，生产输出与事件保留。

gen129 完整 producer 已通过：`/tmp/scriptos-m1-timer-progress-gen129-output/completed.json` 输入稳定，Native Stack/SP 为 PASS、13 根、输入稳定。双侧 guest 探针在 `/tmp/scriptos-m1-timer-progress-gen129-guest/`，新增精确 `sip.SSIP` 清除指令、peer TakeResult 和 ReadyFailed 摘要观测。900秒后中断取寄存器：仍为 SYSTEM8/NORMAL3，PC 对应 SYSTEM kernel 的 `preflight_publish_request_attachments`，返回点在原 InvokeStart revalidation；`hvip=4, vsip=2, vsie=0`。SYSTEM 正在 active Native trap 中处理本地请求，channel hint 已挂起但尚未在 idle 消费；这不是第四根成功或失败摘要证据。

物理调度间隔的起点随后移到 peer provenance 预检完成之后，避免预检耗时占用 guest 时间片。gen130 完整 producer 通过，`/tmp/scriptos-m1-timer-interval-gen130-output/completed.json` 输入稳定，Native Stack/SP 为 PASS、13 根、输入稳定。其 `/tmp/scriptos-m1-timer-interval-gen130-guest/` 尝试 `-icount shift=0,align=off,sleep=off` 作功能诊断，只到 SYSTEM placement，调试中断未响应后主动停止；不计为运行通过。随后恢复原 QEMU 时钟，以原 HS kernel-entry commit 的一次返回读取两个真实 frame，移除启动阶段每次 restore 的断点，运行记录在 `/tmp/scriptos-m1-timer-interval-gen130-light-guest/`。M1 验收仍开放。gen129 已停止运行的 raw 副本及 Cargo target、gen130 icount 运行副本均已清理。

gen130 原时钟探针最终捕获 SYSTEM8/NORMAL3 Ready 成功、SYSTEM terminal submit、NORMAL 实际清除 SSIP，以及 NORMAL peer TakeResult 的 canonical `StaleHandle=3` 回复。Assembler ReadyFailed 摘要 `2d2d5f4e8457082788e0e054c5f81b7d99eecd792192c913ab6d241cdb64aa76` 精确解码为 `Stage::Recover=6, status=6`（该处 status 为 Assembler 的错误映射）。源码因果是 source Invocation create 的两个引用分别属于 caller 与 continuation；terminal commit 已消耗 continuation，transport ACK 再 release 会销毁仍有 caller handle 的对象。成功 submit 现为原 transport retain 自有引用，ACK 与 caller Close 各释放其原引用；失败 submit 的不可见回滚保持原序列。原 peer-source host 用例现覆盖 terminal commit→ACK release→TakeResult→Close，1 项通过。独立审查核对 caller Close 先于 terminal 的清理链；未增加对象或 owner。

原 timer owner 同时依据 formal kernel 只在 resumable idle 设置有限 TIME 的实际调用合同，在 peer deadline 尚未到且无 pending interrupt 时继续运行当前 VM；pending/到期或 TIME(MAX) 的 peer 仍保留原物理切换机会。仅重编 HS 的诊断构建通过，完整 gen131 producer 随后由同一当前源重新开始；本段暂不宣称新的 guest 或完整机器验收通过。gen130 原时钟运行副本已在进程结束后清理。

gen131 完整 producer 随后通过：`/tmp/scriptos-m1-peer-transport-ref-gen131-output/completed.json` 输入稳定，Native Stack/SP 为 PASS、13 根、输入稳定。第一轮 guest 随会话中断结束，未产生后续验收结果；同一组工件重跑于 `/tmp/scriptos-m1-peer-transport-ref-gen131-guest-retry/`，NORMAL 前三根 Ready 成功、SYSTEM 九根全部成功，SYSTEM 第九根在725.447秒回复。1015秒主动中断取寄存器：SYSTEM 正在 `current_formal_virtual_hart` 的 active trap 路径，`hvip=4, vsip=2, vsie=0`；未到 NORMAL peer TakeResult 或第四根 Ready，不能据此宣称 transport 引用修复已获 guest 复验。

现有 channel progress 只在 resumable idle 执行；SYSTEM 持续有 Runnable 服务时，挂起提示不会令其提前进入该路径。沿原 active ecall 硬件/continuation 安全点接入现有 request/provider-terminal/source-terminal progress，并把原 WaitCore 完成事实投影至 scheduler。无 SSIP 且原 source/peer call 均不存在时跳过；有提示原子清 SSIP，已有调用继续沿原 owner 推进，保障 provider Reply 与 caller Close 后的清理。没有新增 owner、队列、active SSIE 或抢占。当前 C1 同批 RV release 增量编译通过，实际整机 guest 复验待新一代工件。两份停止的 gen131 运行 raw 副本已清理，工件及事件保留。


gen132 的 root profile 因 Native26 fixture 使用了不在原批准 roster 的 builder 而拒绝（UnknownSigningKey），不是 PASS。已用原批准的外部 M1 fixture key 通过同一 producer 重建；builder.pub SHA-256 恢复为 `64604158780027a8b39331a01492f0640481db8a32dad05fdea7da1495bcd14b`，两次14产物与3 source records逐字相同；未扩宽 trust list。由实际 Native26 输入重新 derive source/selection/catalog 并同步机器批准。

gen133 完整28调用 producer 通过，`source_inputs_unchanged=true`；原 Native stack proof 为 PASS、13 roots、inputs_stable=true。raw SHA-256=`0bb3dc77d0f703f7db93710e1930addc2145969c8f428fe6042b754ecca907e6`。同产物只读双VM观察得到 SYSTEM6/NORMAL3 canonical Ready 成功（PC+4、a1..a3=0），1003.403秒停止时PC为SYSTEM相对`0x566`。实际ELF对账为`formal_kernel_idle_entry`的终态WFI，表示已走PM fatal D90后的不可恢复idle，不能记为NORMAL4或B3通过。最初将该位置误读为trap invariant loop，随后根据实际反汇编纠正。退出原因用同一产物追加terminal入口观察；事件/脚本保留于`/tmp/scriptos-m1-active-channel-gen133-guest`，未修改guest镜像。


同gen133产物追加单入口观察在88.907秒捕获SYSTEM RawStore主动退出：Native frame为ProcessExitDeclare，status22/WrongState、reason32/RawStore RuntimeState。再从第六次Ready的实际Native ecall PC和ELF `invoke+0x20`定位RawStore基址，fail_after_ready入口捕获caller相对`0x13c04`。实际反汇编与VU栈Result核对为首次Endpoint::Receive返回`UnsupportedOperation=5`（serveSP+0x120 error variant0，+0x124 status5），并非RawStore报告的笼统WrongState来自内核。三次只读探针/事件保留于`/tmp/scriptos-m1-active-channel-gen133-{terminal,raw-fail,raw-result}-probe`，停止后raw运行副本已清理。

沿此失败发现原generic bounded Receive把peer copy Borrow当成本地bulk/control Buffer；真实ObjectAuthority PeerReceiveBufferBinding + peer enqueue/Borrow fixture在旧门复现同一Unsupported，修后完成Receive/Reply/释放，且错binding与旧零附件假设拒绝仍保持，见[peer receive修复](20261023-b3-peer-receive-copy.md)。这给出机制级因果；是否正是gen133首个Receive及NORMAL4闭合仍留下一完整producer/guest确认。

### gen134：普通 UART ELF 的原 load recipe 门

原完整 driver 使用既有外部签名输入运行到 `system-uart-package`：UART 实际 ELF 编译成功，原 `NativeLoadRecipe::parse` 返回 `Unsupported`，尚未进入 machine source approval。日志保留在 `/tmp/scriptos-m1-uart-gen134-producer.log` 和 `/tmp/scriptos-m1-uart-gen134-output/logs/system-uart-package-stderr.txt`。原因是 UART 误用 boot-root linker/flags，缺普通包所需 NOW/RELRO 和页分离；修复复用既有 loader 的普通 Native linker/flags，保留原校验门。此轮不计 producer 或 Guest 成功。

UART 使用原 ordinary linker/flags 重编与签包成功后，沿原 `derive-service-inputs` 导出五包输入，未替换 gen134 原失败工件。完整源 2993B，SourceId=`22ea4c2809f56284f33ef8b8560102e23a33d8e77064247829f854cd484cd1e7`，complete selection=`c0abc30d6d1dd95b4fc798ad6ed0de5f26d9ba1ff988110f8220c97e6c8a042a`；Catalog 524B，ObjectId=`61270277265a2638b1d1e80a2ffc83e8329a860c9282f4609ca9af1d7aaa6141`。机器输入只更新这些实际身份/字节与四实例说明；UART 仍为原 checked instance 3，机器 Device 批准绑定同 SourceId/ordinal。

gen135 已使用新源从头运行原 driver，`system-uart-package`、`root-profiles`、`seed-initial-blueprint` 通过。最终 producer/Guest 结论待同轮完成。gen134 的独立编译缓存已清理；原输出、日志、真实新包和 derivation 保留。

### gen135：五包源与普通 UART 接线后的完整 producer

`/tmp/scriptos-m1-uart-gen135-output/completed.json`：原 driver 31 个调用全部成功，`source_inputs_unchanged=true`；原 Native stack receipt 为 `PASS`、`root_count=13`、`inputs_stable=true`。134217728B raw image SHA256=`7f5401d93802b2d61cec934825ddcb21480aeef816ed03db0b70807580032f0f`。同轮输入包含 B3 PeerReceive Borrow 校验修复、普通 Clock/MM、真实 factory checked target、SYSTEM Assembler Byte 创建授权及 UART Device 激活/Wait/D90 接线。此处仅记录离线 producer；Guest 另列。

### gen135 Guest：B3 Receive 后的 Native provider 授权遗漏

第一轮 `/tmp/scriptos-m1-uart-gen135-guest/events.jsonl` 在 88.126s 停于 NORMAL Assembler `ReadyFailed(status=22)`，SYSTEM6/NORMAL3 已 Ready；所有成功 Ready 仍为 PC+4 且 a1..a3 清零。跨 VM `TakeResult` 这次返回 kernel Success/48B，已经越过 gen133 RawStore Receive `UnsupportedOperation` 的失败点；但不能据 kernel Success 推断 provider 成功。

同一 immutable image 的 `/tmp/scriptos-m1-uart-gen135-peer-native-probe` 在实际 Native PC+4 读取返回 envelope：transport=0、provider=2 (`NotAuthorized`)、delivery=0、无附件、inline=[0,0]。原失败摘要 `f71614f1e9108875860462489389c96f02e1be7266325575364a51c2460faa35` 按实际 `fail()` 域确定为 `Stage::Recover(6), WrongState(22)`，对应首次 DescribeSession，尚未 Catalog/Head 恢复。RawStore Native `authorize_request` 仍走本 workspace boot3 表，未消费 M1 已批准的 NormalAssembler caller。后续修复必须由原机器/profile 明确提供实际 NORMAL workspace/role，不重写 origin 或扩大为任意 workspace。此轮 UART 尚未启动，不计 C2 或完整 B3/M1 成功。

RawStore peer consumer 修复沿原 `M1RawStoreRootBuildProfile` 传入实际 NORMAL workspace 与 Assembler role；post-ELF 由原完整 topology 重建核对，原九行中的 NormalAssembler 域/操作掩码不变。Native M1 Receive 使用同 profile 的授权投影，保留真实 kernel envelope/origin；原本地 boot3 helper保持。私有 ELF metadata 硬切 216B/v2，Ready v10 摘要包含该 pair，无新 registry 或公共 Native opcode。授权因果正反例 1、原 profile/metadata/Ready 4、emitter 2 通过，日志 `/tmp/scriptos-m1-raw-peer-{domain-test,profile-tests,emitter-tests}.log`。这只证明输入及 provider 授权消费，实际 RV/Guest 待下一轮统一 producer。

gen136 在真实五包重编/签包后，由旧 independent source pin 正确拒绝 `root-profiles`。原 `derive-service-inputs` 导出本轮 SourceId=`2872c4e243e74069ecf8a03c41c716264a585ef904c88584ff195eaae4c8937f`、complete selection=`85c15b4ab0d177e1ec534934fb200805302ccfc8968dc26a57ad26bb63ce5e3f`、CatalogId=`e4b301a5329abbd15fb507a6157b9b4f8d0c10d003907e671ff9e79e40fc88c7`（2993B/524B）。仅同步机器实际身份；gen137 重新运行原完整 driver。gen136失败前缀编译缓存已清理，真实包/日志/derive保留。

gen137 原完整 producer：31 calls、source_inputs_unchanged=true；Native stack PASS/root_count=13/inputs_stable=true。134217728B raw SHA256=`7a0fae7bf0a479655a9b2f72068780011036ae754da1cc48200a699b2674528f`，完整产物 `/tmp/scriptos-m1-raw-peer-gen137-output`。同轮 Guest 使用这些 immutable artifacts 和实际 Native 返回回执观察，另列运行结果。

### gen137 Guest：首次真实成功后的连续请求交接

`/tmp/scriptos-m1-raw-peer-gen137-guest` 在87.937s取得 NORMAL Native DescribeSession 成功 envelope：transport/provider/delivery全0、inline=[50,264]；随后SYSTEM进入runtime_stop，尚未UART。复跑同artifact的 `/tmp/scriptos-m1-raw-peer-gen137-hardware-probe` 在实际合并stop分支前只读取得全部CSR，stage=2、satp/stvec/sscratch/sie/stval/scause/sstatus/sepc均与保存值全等。该LLVM合并stop地址不能用来推断硬件前缀失败；实际返回地址rel0x17d442指向 `progress_formal_local_workspace_request` 的Err分支，status=17 (`StalePermit`)。

原 destination 保留completed旧binding，只有PollRequest读到None才释放旧refs；source成功Take并ACK后可立即提交下一条请求，destination直接读到新binding时仍与旧binding比较并拒绝。下一片沿原受保护slot的terminal ACK/retirement事实修交接次序，保留correlation与原引用回收；不放宽硬件核对，不把未知binding当成功。以上只是精确失败定位，修复与连续两请求实际收据另列。

连续请求修复只改原 `production_runtime.rs::progress_formal_local_workspace_request`：当旧slot已submitted且HS返回不同受保护wire时，原terminal ACK合同证明旧请求已退休；take原slot并释放原两引用，在同gate再poll一次消费新wire。旧wire不变继续等待，未submitted的mismatch仍拒绝。第二pass在同gate防止已清SSIP hint后跳过retained新请求；没有新registry/持久状态/递归。未为host测试新增抽象；gen138沿原RV producer/真实Guest验证。

gen138 原完整 producer 31 calls成功、source_inputs_unchanged=true，Native PASS/root_count13/inputs_stable=true。134217728B raw SHA256=`e75066e7364c5011a07d45720b82d279d22f7eb523d451533c531463bd815daa`，产物 `/tmp/scriptos-m1-peer-retire-gen138-output`。连续请求修复未改变五包源批准值；Guest 继续使用实际 Native envelope 观察。gen137已完成编译缓存清理，输出与失败probe保留。

gen138 Guest `/tmp/scriptos-m1-peer-retire-gen138-guest/events.jsonl`：96.454s Native DescribeSession全Success+[50,264]，96.696s下一ReadRef正常返回provider3(NotFound)/transport+delivery0；连续两请求不再触发旧slot StalePermit。随后NORMAL以StageCatalog7/status10(WouldBlock) ReadyFailed，摘要`76f089a273273c24bf1eeaec79cfd99792b00e7a79c7ba1281e26d8b234ab0d6`按原fail域核同。此时SYSTEM6，Package未Ready；原catalog调用把明确未接受的StartWouldBlock直接传为启动失败，下一片沿原outer deadline补caller等待/重试。只读同时确认Package Native caller policy仍本workspace-only；现profile已有exactNormalpair，后续consumer将复用，不新增机器字段。尚未UART。

Package Native peer消费修复复用已存在的M1 profile NORMAL pair：原CallerPolicy增加M1构造，默认local-only保留；peer只允许DescribeCatalog/ReadCatalogRange，真实kernel origin与sender相等、非delegated/reply及BootRoot/BootServiceSet结构核对保留。Package Ready硬切v12并绑定samepair，metadata/emitter/machine不新增字段。实际VerifiedCatalog owner两读取及错scope/role/subject/generation/委托/reply/第三op拒绝、默认旧policy拒peer、local原consumer可用，在一条定向测试中通过；原Ready定向1项通过。日志 `/tmp/scriptos-m1-package-peer-{owner-test,ready-test}.log`。原catalog caller StartWouldBlock等待片与这片共同交下一轮producer/Guest，不据此声称NORMAL4或完整B3完成。

Catalog caller等待片在原invoke入口仅重试明确StartWouldBlock且snapshot关闭成功的调用，沿原trustedClock/outerEnd与已有sleep继续；Describe/Range共用，已受理WaitWouldBlock或未知关闭不重Start。原Fake实际调用序列定向1项通过，日志 `/tmp/scriptos-m1-catalog-readiness-retry-test.log`；两处既有sort输入摘要复核更新，86项匹配，数字与waiver不变。

gen139原真实五包签包后由旧source pin拒绝；原derive导出 SourceId=`777d9faabec66b8b25a3016caf18b20a872c20f098c4477205a8f995ae53fa69`、complete selection=`05272501ffb1e2fd56d01a0ec740262e778ccc8bf61fab535f575c85bb34a5d0`、CatalogId=`37cb999aeecd7aeaaca3393295e71eb7ce33f61e93698a6310ce606e403b1fce`（2993B/524B）。机器只同步实际身份，gen140重新跑完整driver，已过root-profiles与seed。gen139失败前缀编译缓存已清理，实际签包/derive/log保留。

gen140完整producer31 calls成功、source_inputs_unchanged=true，Native stack PASS/root_count13/inputs_stable=true。134217728B raw SHA256=`6d233ff885a779fe652a7bc41f3b5cb0173669ca421d575286709d9673342a17`，产物 `/tmp/scriptos-m1-package-peer-gen140-output`；实际Guest验证Catalog等待/授权及后续主链。gen138已完成编译缓存清理，实际Guest与immutable输出保留。

### 2026-10-24 续：gen140 Catalog已通，持久化的零附件descriptor遗漏

Guest在267.859s达到SYSTEM8；269.193s DescribeCatalog全Success+[488,0]，269.243s ReadCatalogRange全Success+[524,524]。原caller等待与Package peer授权实际越过。随后Persist阶段DescribeSession+[106,264]、ReadRef providerNotFound，269.942s NORMAL报StagePersist8/WrongState22（摘要9f09de2a...）。此时尚未UART。

实际persist库对None Head原本支持成功。原peer `local_workspace_peer_source_binding` 只在attachment_count==1时读取descriptor，0附件一律要求descriptor INVALID；正式BeginObjectPut为inline2/descriptor4/attachments0，CAS为inline1/descriptor13/attachments0。shared normalize已有正式形状，因此Begin在源kernel入队前被InvalidDescriptor拒绝，经StartRefused映射为WrongState；不是首次Head创建规则拒绝。下一片只修descriptor与附件独立消费，Borrow仍来自唯一真实附件，原16-word和typed normalize门保留。

零附件descriptor修复仅原production_runtime.rs：有descriptor按实际attachment_count读取；无descriptor却有附件拒绝，Borrow仍来自实际唯一附件。真实ProductionObjects immutable ControlBuffer arena/HandleTable测试用正式Raw codec验证Begin4/CAS13均为NoCopy并保留exactwords，错header附件计数拒绝且refs不变；1PASS，日志 `/tmp/scriptos-m1-raw-no-copy-descriptor-test.log`。该kernel文件不在Native sort literal输入内，未改sort或persist/recover；gen141原完整producer继续验证实际写入链。


### gen141：NORMAL 持久化后第4根 Ready（2026-10-24）

- 原 producer 31 调用全部完成；13 根 Native 静态栈门 PASS，source snapshot 一致。原 raw 134217728B，SHA-256 `05d39286c0603afaa4ca787708f677b8060cbdefc69d7c64c5154a819efae6a8`。保留 `/tmp/scriptos-m1-raw-descriptor-gen141-output`、`/tmp/scriptos-m1-raw-descriptor-gen141-producer.log`。
- 真实 Guest `/tmp/scriptos-m1-raw-descriptor-gen141-guest` 的 NORMAL Native TakeResult 在原 VU 返回点读取信封：Catalog Describe/Range、Raw Begin/Write/Commit/CAS 后继续；285.301s 信封 inline `[107,1]`、287.049s `[108,108]` 且 transport/provider/delivery 全0；288.586s NORMAL 第4根 Ready 返回 Success、PC+4、a1..3清零。
- 因而这轮真实执行越过 gen140 的 StagePersist/WrongState；此时 SYSTEM Package 已 Ready，SYSTEM Assembler/普通 UART 仍在继续观察。未以 NORMAL Ready 代签 C2/B3/M1 整体完成。


- gen141 后续于1073.151s主动中断取快照；未记录 ReadyFailed/fatal，仍为SYSTEM8/NORMAL4。实际PC `0x53cafffe` 相对SYSTEM kernel base `0x53a5b000` 为 `0x254ffe`，原ELF确认 `blake3::portable::compress_in_place`；`sepc=0xa3f8b83c`。该采样不是完整SYS主链完成或静态停滞证明。原harness随后关闭QEMU，保留实际运行盘 `run.raw` SHA-256 `f1ef86a1d092ff913a36af39ef794a2947a2af9418578382ecef3b29eedd32b2`，继续用六包gen144观察。已清理141/142/143的完成Cargo缓存，保留所有output、实际包和logs。


### gen144 原停止盘恢复：T6缺口，未混入Source修复

精确Source分支诊断先以gen144停止盘副本启动，112.408s NORMAL ReadyFailed status22/digest `f71614f1e9108875860462489389c96f02e1be7266325575364a51c2460faa35`，对应原StageRecover6/WrongState；SYSTEM7/NORMAL3，Source探针未启用。此是真实恢复拒绝，不算Source两分支命中或通过。

目录 `/tmp/scriptos-m1-source-begin-gen144-probe` 的 `recovery-result.json` 保留前后事实。原停止盘前后SHA均为 `285504e2260820bbd1e3262221a50f6815b328080d2fa63fece5f3330da08d91`，只运行副本，停后副本SHA `9b1313c7cfa2b5c68acb227acf69ec9c7a3b4a2d48b7bfbcdf6ce89181b33e13`。

T6恢复拒绝单列待处理，不改变Source预算/恢复合同以绕过它。Source当前定点复现改用原始gen144签名盘副本 `/tmp/scriptos-m1-source-begin-gen144-fresh-probe`、port24772；无产品改动。

### peer terminal ACK 引用收尾修正（2026-10-24）

沿实际 owner 盘点发现上文“释放原两引用”不准确：destination create 为2（observation、continuation），enqueue 为 FIFO retain 后为3；Receive 将 FIFO 引用交给 Reply；terminal commit 释放 continuation，Peer Reply 消费再释放 Reply 引用，最终 ACK 仅剩1份 transport observation。原 `progress_formal_local_workspace_request` 连续 release 两次，第二次在 debug 下触发 stale assert，release 构建中静默返回。现只保留一次 release，slot retirement/同门 repoll 保持原逻辑。

复用 `ipc_core::tests::peer_caller_delivers_through_the_original_endpoint_and_reply_owner` 补核真实 Reply 后1→0，以及 queued timeout 后 terminal/ACK 仍保留 FIFO 引用、由后续 Receive 清理至0。命令 `cargo test -p sos-kernel --lib --features formal-m1 peer_caller_delivers_through_the_original_endpoint_and_reply_owner -- --exact ipc_core::tests::peer_caller_delivers_through_the_original_endpoint_and_reply_owner --nocapture` 实际1 passed/0 failed，1625 filtered out。

这项修正不据此解释 gen144 的 InvalidHandle2。正在运行的 `/tmp/scriptos-m1-source-progress-gen144-probe` 仍使用原 immutable gen144 工件；新源码尚未重建 Native/整机。该探针取消两处成功路径条件断点，仅在原 runtime_stop 读取 saved callee RA/Result/原 owner，Source 三条 AlreadyCompleted 叶在 SYSTEM9 后启用。

### gen144 精确停点与 committed MM 校验修正

上述 probe 在975.931s达到 SYSTEM9 Success/PC+4，NORMAL4也已成功；1167.992s在 dispatcher 最后一个 current 分类失败后进入 merged stop。saved callee return相对kernel为0x17d308，对应 `validate_formal_current_ordinary_system_trap`；最后返回7不等于已经定位前面的PM拒绝原因。当前 Native frame为真实PM `0x4fccf528`，实际 `regs[1]=0xab7ff75a`、PM base=`0xab7ff000`，故Native RA为0x75a，处于 `request_deadline → ClockNow`。target=`0x8000001000009` 的tag8是Clock，尚非StartCommit。早先把旧kernel stack中的0x4da8当Native RA、把tag8当StartPermit的转述已撤回。

三条Source18叶本轮未命中。此停点的sp+0x19b0不是progress Result，不解读成B3错误；observer按ObjectRef补读Invocation slot的偏移另有0x1000算术差，相关派生slot字段无效，已在probe的 `diagnostic-offset-correction.json` 标明。直接frame、GPR、saved RA、Source原owner和Source叶的s11直接槽读法不受该偏移影响。原始签名盘SHA前后不变。

窄查发现一个独立可复现的PM准入问题：Post-MM PM validator调用 `preflight_formal_c3_committed_mm_canonical_handles` 时，全表 `has_unpublished_staging` 会拒绝MM合法保留的cap-free SourceReserved。Source Begin至Seal跨Native调用持有该槽，与已Committed五个canonical身份无关。现删除这处全表guard，保留五个selector的Occupied/type/exact rights/唯一引用、ProcessSelf、Committed handoff、Active control和ledger事实；首次MM Ready的全表staging拒绝保留，Source发布/abort仍归原owner。

原 `production_committed_mm_canonical_handles_allow_runtime_buffers` 测试扩入绑定当前Active MM的Source reservation：使用原formal host harness的 `RUST_MIN_STACK=67108864`，删前实际Err(OperationDenied)，删后full committed validate为Ok，原missing/wrong rights/duplicate反例同项通过。红/绿日志分别为 `/tmp/scriptos-m1-committed-mm-source-reservation-red-64m.log`、`-green.log`。首次直接用host默认栈运行在fixture栈溢出，留在 `-red.log`，不作为机制红控制。没有改变Guest栈或预算。

当前Guest未取得MM table snapshot，因此不声称SourceReserved已被证明是这次PM停止的实际原因。gen145以这项校验修正和单次ACK release重新运行原完整producer/Guest，原六包source批准值保持。

gen145原producer实际34 calls完成、source_inputs_unchanged=true；Native stack/SP receipt PASS、root_count13、inputs_stable=true。输入快照SHA=`e8ad47f913bce92e4b89c38ddfb170a7b04d1b51e94d22578be045975d95dad0`，SystemKernel SHA=`761a8a8388c72b5dee4373dfa099950324acf53b57272108d3915a68fea4f3de`，134217728B签名raw SHA=`828adc9a124f7f499c4193b28f4a97726eba5bf5dad6085d2bcb9f6a515502aa`；产物 `/tmp/scriptos-m1-pm-source-gen145-output`。Guest `/tmp/scriptos-m1-pm-source-gen145-guest` 已在261.417s NORMAL4 Success/PC+4，SYSTEM8已Ready；后续普通主链结论另列。

### T6 原停止盘的Host只读数据定位

两轮仅低频DescribeBootContext hook的T6探针仍在NORMAL Recover6/WrongState22停止，且该hook零命中；没有取得未折叠Error，不把缺观察当产品拒绝原因。目录 `/tmp/scriptos-m1-t6-recovery-gen144-{error,context}-probe` 保留原结果与原盘未变证明。

随后以 `/tmp/scriptos-m1-t6-disk-reader` 临时Host程序复用 `packaging::raw_store_mount`、原Ref/Object verifier及 `assembler_preparation::recover` 只读检查实际盘。whole-disk不是RawStore geometry；实际runtime store窗口来自manifest的LBA133120，offset68157440、length66060288。原盘SHA仍为285504e2…08d91。挂载anchor501、RecoveredOpen/session2、store69×32。

实际M1 NormalAssembler是domain6，Head sequence130，ObjectId=`cf1d076cc89f8005ce862ade68c39c1fa821bb930f63c3145b08d78a25415037`；完整对象验证、PreparationRecord parse与原recover均成功，record762B，catalog634B及Id/commitment与gen144 selector相符。domain4为SystemAssembler，对照Head136指向同一对象；不由codec中workspace count或action名称推断caller归属。结果 `/tmp/scriptos-m1-t6-disk-reader/result.txt`，专属编译缓存已清理。这只证明静态停止盘的该记录可恢复，不能代签Native Raw传输或T6 Guest。

### gen145 Source 精确重放与 birth 时序

真实 Guest 在992.091s达到SYSTEM9，NORMAL4在261.417s已Ready；1190.548s命中实际Kernel `find_creation` 的Closing/AlreadyCompleted18叶。Source slot18/gen1的原Creation与请求完整480B全等，调用来自MM的Source Begin，virtual/residency=282/283、object83/gen1、mapping84。不是ReplyConsumed或Invocation非Pending分支。结果 `/tmp/scriptos-m1-pm-source-gen145-guest/observed-result.json`，原签名盘前后SHA不变，QEMU已关闭。UART/Terminal仍未观察完成。

生产dispatcher现对已lookup到的owner核完整Creation后观察其原状态，仅缺失owner进入birth。并将Begin限定为原metadata提交；Building不声明backing committed，现有Query及Write前置负责Provision。原Prepare barrier和Write对双backing Committed的要求均保留，没有新状态/owner/预算。此前Begin在metadata之后的物理交换遇Err，会让MM journal仍为phaseNone，下一Receive前的恢复执行Cancel；真实首次Closing原因另由原gen145窄探针记录。此时修复尚待新Native producer/Guest，不据代码变更声称主链已通。

原 `factory_birth_consumes_original_import_bounds_and_keeps_closed_ack_replay_until_next_birth` 定向1 passed/0 failed（formal-m1、RUST_MIN_STACK=67108864），核metadata Building、exact replay不重收费、closure观察及物理ACK前不复用。日志 `/tmp/scriptos-m1-source-birth-metadata-test.log`。该Host用例不执行RV-only dispatcher，新时序仍由下一轮actual Native/Guest验收。

### T6 Native 记录字节已捕获

`/tmp/scriptos-m1-t6-recovery-gen144-native-error-probe` 在实际Normal Assembler context捕获Recover→Record(Format)，解析长度762B。随后 `/tmp/scriptos-m1-t6-recovery-gen144-record-bytes-probe` 在同实际ELF的parse入口读取完整a1/a2：762B全0，SHA256=`3d16737e0dd5faea0544eedaf3c13473dfe6e5efd2eb6b6bcad41065c7d8e737`，原raw owner窗口前128B也为0。Host原记录SHA256=`1718731725a858b0d8bb53cecd5395a107c138ab12b0d2f8ee5e75f5be1da21e`，367个非零字节全部丢失。实际Native PC+4/GP/SP/SATP/HGATP已核同context；原停止盘SHA不变，QEMU已关闭。

静态因果定位到RawStore `read_object_range`：verifier与peer输出共用TRANSFER_SCRATCH，publish的exact self-copy没有复制，显式drop(verifier)先于真正ReplyCommit，把已验证输出清0。修复与新Guest结果后续列出；不修改PreparationRecord格式或放宽解析。

修复复用原mutation scratch中的两个32KiB path，等大小合为二维数组后给range verifier独立64KiB输出；原mutation调用分别借原path，未增加映射、内存预算或owner。验证成功后复制到TRANSFER_SCRATCH，verifier Drop仍清私有区。原 `object_range_requires_exact_claim_and_full_identity_before_exposing_staging` fixture增核发布副本跨Drop保持实际payload、private区清0及未写尾部不变，定向1 passed；实际M1 RawStore RV release编译通过。日志 `/tmp/scriptos-t6-raw-range-{host,native}.log`。首次Host命令缺既有boot-handoff feature的配置失败保留，不计机制反例。

gen146完整producer使用上述Source/Raw两片，源码冻结后开始；Guest将分别运行新签名盘主链，以及新签名boot/source区配原停止盘完整runtime RawStore窗口的恢复。后者保持原Head/anchor/record字节，不能将旧gen144整盘与新compiled Manifest混配。

gen146原34 calls完成、source_inputs_unchanged=true；原Native stack receipt result=PASS/root_count13/inputs_stable=true。完整source SHA256=`61ff0eeeafb91b07145982b3cf3245417d64dbe8b91ea485aa79b8e1517dbb28`，SystemKernel SHA256=`06f552d91fac1089e1933efc1bae2c80dc1265eed6f1566c49b5be2a3716933e`，134217728B签名raw SHA256=`aff6cb6682f82ad7dbfeef2a7550a853e560005954c36768b49e620cec5d2ced`。目录 `/tmp/scriptos-m1-source-raw-gen146-output`；完成后清理gen145自有2.2GiB Cargo target，保留全部immutable outputs/probes/停止盘。

fresh主链 `/tmp/scriptos-m1-source-raw-gen146-guest` 使用实际gen146符号，移除旧Source叶偏移；InvokeStart/TakeResult只在已观察UART map或Terminal banner后开启，完成要求另外在物理QEMU串口输出中取得完整banner。T6 `/tmp/scriptos-m1-t6-recovery-gen146-fixed-probe` 核新manifest实际同一窗口后，保留gen146签名prefix并只复制旧runtime窗口；原/复制窗口SHA均 `ff6e05f87d0567ac6298f3d75da7df7badefa6d8c8857ff2f04b34b01984df27`，两原盘不变。此处仅记录输入与启动，结果另列。

T6修复真实结果：115.418s实际Normal Assembler parse输入762B与Host原record全等（SHA17187317…1da21e），raw owner头同样恢复；336.504s NORMAL第4根Ready返回Success/PC+4。探针在约定成功点停止，SYSTEM8/NORMAL4，没有ReadyFailed/fatal。runner/GDB exit0、QEMU关闭，gen144原停止盘与gen146原签名盘SHA前后不变。完整结果 `/tmp/scriptos-m1-t6-recovery-gen146-fixed-probe/RESULT.md`。这关闭该PreparationRecord全零恢复缺口，不代签完整M1重启身份/session矩阵。fresh主链258.459s也达到NORMAL4，后续普通服务继续运行。

### Source 首次 Closing 的真正前因与缓存淘汰

`/tmp/scriptos-m1-source-transition-gen145-probe` 在1047.548s达到SYSTEM9；1260.725s于第一次Source18/gen1的Provision内、phase写入之前停止。14页VirtualReserve(282)的首Prepare已真实被HS Rejected(ResourceExhausted)，virtual custody Unsent→Absent，cache custody仍Unsent；随后才由Building写Closing。不是后台Cancel先触发。返回编码只解已由actual ELF证实的低两字节tag2/status6，高位padding不解读。原Source Begin前12笔实际分布0..5、9..14，6..8/15..17为OrdinaryOutput；Source18是第13笔Source，不能由slot号推成第19笔。

HS该VirtualReserve仅可能先在128个operation槽或virtual quota拒绝；本轮没有HS表快照，不指定其中一个。actual manifest virtual4096，原SYSTEM RootImagePlan投影initial virtual2959/preserve2324/resident2941；Package/Assembler各2MiB NativeHeap另含guard的virtual reservation共1028，仅这两项与initial已为3987，说明实际余量很小，但不是拒绝时完整usage。

生命周期窄读确认MM消费者没有遗漏Close：OrdinaryPrepared真实ReplyCommit后立即Transferred并逐个typed Close，全部已知成功才acknowledged。剩余Sealed引用是Package keeper；同一launch完整publication coverage获取6个Source，下个launch又新建，当前没有命中复用或淘汰。事实 `/tmp/scriptos-m1-source-cache-lifetime-facts-20261024.md`。

因此撤回gen146的纯metadata Begin时序候选，恢复原Provision位置；保留完整Creation重放修复。实际修复在原Query gate仅对Sealed、keeper_reference且references==1的owner调用既有factory Cancel，然后继续原Close/HS ACK/business ACK。public、Move或result escrow引用存在时不淘汰；不增加缓存表、资源预算或Package操作副本。

gen146 fresh在1126.557s仍fatal：actual Native MM rel0x730e4的unimp，原exchange_source_operation返回分类处status11 InvalidDescriptor；它未解决底层容量拒绝。原signed raw SHA不变，QEMU已关闭，结果 `/tmp/scriptos-m1-source-raw-gen146-guest/observed-result.json`。上述cache淘汰修复尚待下一轮Native/Guest。

原对象gate新增定向 `unused_source_cache_evicts_after_last_consumer_and_waits_for_physical_ack`：真实Provision/Write/Seal、public duplicate与table Close后仍有消费者时不淘汰，最后typed Close后原factory Cancel进入Closing；Release未知时保持Closing且business ACK拒绝，真实Close完成后才ACK。formal-m1/RUST_MIN_STACK=67108864实际1 passed/0 failed，日志 `/tmp/scriptos-m1-source-unused-cache-test.log`。gen147原完整producer已用稳定源码开始；下一主链同轮合并串口RX与HS错误窄叶观察。

gen147原34 calls完成、source_inputs_unchanged=true，Native stack PASS/root_count13/inputs_stable=true。source SHA256=`808461aa28277d491a17b5943fd712aaff00135858519fc9abf1adaa86aa13f3`，SystemKernel SHA256=`8c02d4c910c1edefe57f4b9e0da56006c9b604a912b34ee26ded95c887126eca`，134217728B raw SHA256=`ef3f3effbc168ba6adc36f69dbb769b0e17e9c0d2328da38361e46c2dde1a5c2`。产物 `/tmp/scriptos-m1-source-evict-gen147-output`；上一146完成的自有Cargo target清理，outputs/Host及Guest证据/停止盘均保留。

### gen147 普通装配拒绝现场

主链 `/tmp/scriptos-m1-source-evict-gen147-guest` 达到NORMAL4@241.698s、SYSTEM9@917.395s，均Success/Native PC+4；1095.369s在SYSTEM自然停止，UART/Terminal NodeReady与RX尚未到达。实际Native gp/唯一ecall集合核为SYSTEM Assembler，frame的a7=2为CurrentExecution，a0=2为ProcessExitDeclare，a1=7是OperationDenied退出状态，a2=14是Assembly阶段；不能将a1误读为operation。此处尚未捕获被映射前的assembler_ordinary::Error，不能指定为MM业务拒绝或具体内核拒绝。

次级Kernel停止由actual relRA17bd5e定位到formal_handle_ordinary_process_exit的合并出口。其前一真实callee返回rel17bd4e对应prepare_formal_ordinary_process_exit_declare，原sret的Err payload为UnsupportedOperation5；不把这个次级退出不支持当作首次装配失败原因。

停止前以QEMU物理读取保存原HS账目，读前后PC/SP/SATP/VSATP/HGATP全等。SYSTEM限额virtual4096/preserve3584/resident4096，实际usage4083/2724/3391，128个operation槽使用75、剩53，lastOp301；NORMAL实际usage1694/1346/1686、仅1个operation槽。原ResourceExhausted错误叶未命中，本轮不能认定为HS journal满或14页quota拒绝，也没有证据宣称keeper-only淘汰已在Guest发生。原签名盘SHA前后不变、GDB/runner exit0、QEMU关闭。原events与逐workspace物理header/operations/usage保留在该目录。

下一窄观察复用同一gen147工件与fresh私有盘，目录 `/tmp/scriptos-m1-ordinary-error-gen147-probe`；仅在SYSTEM9成功后核同一Assembler原frame/base并观察其首个fail_ordinary原Error和首个MM Failed构造，不重复peer/UART成功路径观察，不改产品状态。运行结果另列。

### PM 初始 Move 元组的生产入口修正

静态调用链确认，BootRoot Assembler 的原 `preflight_formal_ordinary_invoke_start_with_clock_into` 先调用 C4 `validate_start`，之后才解析 descriptor 并建立 StartPermit Move proof。此处、后续 `validate_request` 及 bulk publication 前的 proof 附件核对仍固定两个附件，拒绝已有 UART 的五附件和 Terminal 的四附件计划。

修复在 framing 阶段接受原 ABI 的 2..=8 附件；解析后依原 `CoreInitialPlan.moved_extra_count` 精确核数，并按原 `proof.initial_moves()` 核对象、Move、rights 和 source handle，再构造原信封。没有新增 schema、opcode、authority 或 owner。机器原 policy 与 lifecycle 的完整计划核验继续负责实际元组准入。

定向测试 `ordinary_pm_start_accepts_checked_uart_and_terminal_move_counts` 使用现有 UART/Terminal 计划核两个入口成功、首入口一附件拒绝和解析后少附件拒绝。root checkout 的 `cargo test -p sos-kernel --lib --features formal-m1 ordinary_pm_start_accepts_checked_uart_and_terminal_move_counts` 实际 1 passed/0 failed，日志 `/tmp/scriptos-m1-pm-extra-tuple-root-test2.log`。gen148 原完整 producer 正在构建；不据该静态问题指定 gen147 的首次失败原因，也不据 Host 测试关闭 UART/Terminal Guest 门。

### gen147 原始 Error：Namespace factory 拒绝

第一轮窄观察 `/tmp/scriptos-m1-ordinary-error-gen147-probe` 的 Native 叶零命中，仍在原位置自然停止；过滤曾使用 Ready restore 时的 `vsscratch`，不能由零命中判断没有 Error。修正观察 `/tmp/scriptos-m1-ordinary-error-gen147-fixed-probe` 仅按实际 Assembler gp 和 SYSTEM hgatp 匹配，894.887s 达 SYSTEM9 后成功安装原叶。

1071.773s 在实际 `fail_ordinary` 入口捕获原 Error：tag14、KernelCallError variant0、KernelStatus7 OperationDenied，原24B保留于events。actual Native RA相对ELF为0xe00c；原反汇编沿0xa0a0 ecall→0xa0c2→0xd7e6→0xdf92→0xdfec→0xe008，确认失败操作是 StartPermit::CreateNamespace(op5)，原status来自s6=7，发生在PM Start之前。首个MM Failed为op6/status4 Pending，是合法轮询，不能代作该失败原因。此时尚未确定Namespace内部拒绝叶或具体目标实例。

停止时SYSTEM/NORMAL为9/4，HS usage及75个使用槽与上轮相同，物理读取前后寄存器全等；GDB/runner exit0、原签名盘SHA不变，QEMU关闭。精简结果 `observed-result.json` 与原Error/GPR、实际盘、HS快照均保留。gen148后续观察将沿该原Namespace gate区分子检查，不用PM元组修复解释更早的失败。

gen148 原 producer 34 calls 完成、source_inputs_unchanged=true，Native stack/SP receipt PASS/root_count13/inputs_stable=true。source SHA256=`4836355855ecbd7712084de76be519f706f224b2607da3ac8a3754d57372c92e`，SystemKernel SHA256=`c6749bfe8935e08cae8bfd7f5cd22aa0bf58d15cc1e5d7ef5de9e1e4afb373d8`，134217728B raw SHA256=`ded1912e8e66433e1f78c20d76bf81e4732ab75b850e95362a270587100a08ed`。工件 `/tmp/scriptos-m1-pm-tuple-gen148-output`；已清理完成的 gen147 自有 Cargo target，全部工件、Guest 日志及停止盘保留。

gen148 Guest `/tmp/scriptos-m1-pm-tuple-gen148-guest` 达NORMAL4@238.944s、SYSTEM9@927.987s。1050.745–1050.758s 记录到一笔Namespace创建：四个子gate及最终返回均成功，返回Namespace handle。1117.823s仍在原Native fail_ordinary捕获Kernel7、RA相对0xe00c；UART/Terminal尚未Ready。

该轮Namespace过滤要求Ready阶段已见VSATP，但最终Assembler的实际VSATP `0x80009000000425f9` 不在采样集合，故后续调用可能漏收，不能将前一笔成功当作最后失败调用。修正观察改用实际SYSTEM kernel PC范围和hgatp，并增加Native op5入口/返回及原Factory页读取。GDB/runner exit0、原盘SHA不变、QEMU关闭；原events和限制说明保留在 `observed-result.json`。PM修复的独立源码审读未发现越界或部分Move提交：数量受原plan约束，完整source/escrow/grant在单一IPC提交尾部复核；不代签Guest成功。

### gen148 Namespace 拒绝已定位：UART 实例批准值错位

修正后的 `/tmp/scriptos-m1-namespace-gen148-fixed-probe` 使用同代 gen148 停止盘的私有副本，是恢复诊断。NORMAL4@332.391s、SYSTEM9@1017.652s，随后捕获完整三笔 Native StartPermit::CreateNamespace(op5)：loader 的 checked instance2 和 reporter 的 instance1 成功；UART 在1212.405s请求 checked instance4（wire ordinal5），1212.414s返回 `[7,0,0,0]`。三笔 SourceId 均为 `3b1b0b4df7df6b7784511b7aff4a64fa8d3880e389e907c4afa7551ce28c5ad7`。

UART 的 current-provider、retained-owner 检查成功，未进入 permit IPC Move 或 namespace-binding；外层原 Result 为 Err(OperationDenied7)。机器 `ordinary_uart_target()` 却批准 instance3。输入数组中的 UART 是第四项，完整 SOSWSEL2 依 deployment key 规范排序后是第五项，不能直接使用输入数组序号。现将独立机器批准值改为4，保留内核原 SourceId+checked-instance 精确匹配。gen149 已开始原完整 producer；尚未据此关闭 UART/Terminal Guest 门。

诊断原盘前后 SHA256 均为 `eb500cef415409f5b19c19063e8c74e2ea42e7922bcdcbbcb2847ea724e5378b`，仅私有副本发生变化。GDB/runner exit0、QEMU 已关闭，原 Factory192B、子 gate 返回、Native PC+4 和 HS 物理快照保留在该目录。

gen149 原 producer 已完成34 calls、source_inputs_unchanged=true，Native stack/SP receipt PASS/root_count13/inputs_stable=true。source SHA256=`1fc869dbe51775bba4fea28d2858ca6dd18676f82eabc78d142863b427aa185a`，SystemKernel SHA256=`d2a11df939f73f44773dfb2a67e37fd08b6b6dc8bab36f0a522ffcde736884ed`，134217728B raw SHA256=`25af0f942ab1a5ae97b57374231bcb4e78d03c05f41a4a8692c45cde80c46e23`。工件 `/tmp/scriptos-m1-uart-target-gen149-output`。临时 Host harness 用实际 host-producer rlib 解析本代 `ordinary-source.bin`，确认canonical keys顺序为app/reporter/loader/terminal/uart，UART index4与本代生成的机器 SourceId+instance4配置一致；完整结果在 `/tmp/scriptos-m1-uart-target-gen149-guest/selection-projection-result.json`。fresh Guest 已启动，后续结果另列。

gen149 fresh Guest 已达NORMAL4@236.690s、SYSTEM9@946.722s。loader instance2 的 Namespace 在1015.795s成功，reporter instance1 在1073.581s成功；UART 在1164.600s携带原SourceId及checked instance4请求，四个子gate均通过，1164.613s实际Native PC+4返回 `[0,0xd00002a000018,0,0]`。这关闭了前述machine pin3导致的Namespace拒绝；后续PM/UART/Terminal/RX仍由本轮继续观察。

本轮被runner原1800s观察窗口主动中断，非自然失败；未捕获UART DeviceMap、NodeReady、Terminal或RX。1799.718s快照处仍在内核运行，原Native frame为CurrentExecution/Yield，不能据此认定UART已经Live或activation挂起。HS物理读取前后寄存器全等；SYSTEM usage4068/2724/3376、operation槽71用/57空、lastOp301，不能单凭这些计数归因cache淘汰。GDB/runner exit0，QEMU已关闭；原raw前后SHA256仍为25af0f94…c46e23，私有停止盘SHA256为 `081b073f755f83607e8c97eab643bbfd07acf44fd80c0d8a396b07b31d3b3f24`。精简结果在本轮 `observed-result.json`。后续同代恢复观察去掉固定时长截断，继续至实际成功或原错误，不为尚未观测的机制添加产品修复。


### Source8 / ABI27 与 ordinary Identity bulk 首次联合构建

Root 已合入 ABI27 的 generic ordinary provider/CallerSource、Identity provider/Credential recovery consumer，以及原 MM→MemoryControl→Buffer publication 的 ordinary Identity 单页路径。能力预算沿 checked source、Duplicate、PM Move 到 staged grant 保留原 u64；Entropy Startup 精确绑定 Credential 的 CallerSource。此次没有增加 BootRoot 或第二权限注册表。

`/tmp/scriptos-m1-source8-root-gen150-ordinary-output` 产出8个真实签名普通包，原 `derive-service-inputs` 与机器批准 `root-profiles` 逐字节对账通过。实际 SourceId 为 `b9c605ac0e538d0ab07f0cb74671d11b3c3979f3f78c614d2e7de54aac5dfa0e`，Source 8654B，v5 selection 1152B；canonical keys 为 app/credential/identity/reporter/loader/terminal/uart。Identity 符号 `0x22000..0x23000` 对应独立 RW PT_LOAD，FileSiz0/MemSiz4096，原批准单页 offset 无需变化。完整 facts 在 `/tmp/scriptos-m1-source8-root-gen150-derived/approved-value-facts.json`。

Root 原 PM tuple 定向回归1 passed/0 failed，日志 `/tmp/scriptos-m1-source8-root-pm-test2.log`；修复了合入时 Host 非test缺失 RV-only helper 的 cfg，以及未随额外fixture合入的孤立test re-export。Kernel/MM 的普通 publication wire、原 Boot bulk 与真实 Identity geometry 定向证据沿独立patch收据保留，不能合称 Guest 已消费。

完整 `/tmp/scriptos-m1-ordinary-identity-gen150-output` 已完成13个根服务及两kernel构建，但最终 assemble-source 被原 graph 正确拒绝：`EndpointDependencyMissing { root_index: 8, provider_index: 6 }`。SYSTEM Assembler 新增 Entropy client 后漏了相应启动依赖；拒绝发生在全部 local root exact/PM/Namespace/静态bulk检查之后。修复应只补原 M1 Assembler 构造与独立recheck的 Entropy bit6，随后重建其真实kernel编译输入。此失败代没有 signed raw 或 Native stack/SP PASS，不代签 ABI27 整机、ordinary Identity consumer 或 M1 完成。


gen151 在上述两处补齐 Entropy bit6，原相邻 M1 Assembler 工件用例1 passed；原错误代的 prepared/kernel 保持不变。新完整代 assemble-source/HiveBase/签名盘已通过。第一次栈门停在旧源码指纹，不是栈超限。核18个变更模块与实际ELF后，SYSTEM MM自递归由原17个增加2个，均来自 `CollectedLaunch::service_configuration` 的 `ServiceClientBinding` 排序；每个已核client槽只绑定一个provider，总数受原64实例×32槽约束，quicksort/median3深度分别23/3。固定具体owner、元素与tuple key后补证明，旧sort bounds不变；`mm_registry_ordinary` 新publication排序仅存在于test。原sort证明13项通过。

同一批实际gen151产物重新运行原Native栈/SP门，13根全部PASS，inputs_stable=true、producer编译输入前后全等。复核目录 `/tmp/scriptos-m1-ordinary-identity-gen151-stack-recheck`；原首次失败收据保留，整体收束值记 `/tmp/scriptos-m1-ordinary-identity-gen151-output/completed-after-sort-review.json`。source SHA256=`24a49deafbd25ab3d9ea6ef3e4af43bf43ca05d68b0f4f71a9e735b98d4e6f4b`，SystemKernel SHA256=`c06377ec809e2de233f2a91e3775b7f747c3bab3520d8802038202499419eb61`，boot ELF SHA256=`e67e7ae4fed82b3b4d08b89adb56ecea14ccf80048295a815a5e82a5d575a307`，134217728B raw SHA256=`af394b6d6db2a2a754d5ff829d332881ed8b34320850abd364bb0c74e965d527`。

Guest `/tmp/scriptos-m1-ordinary-identity-gen151-guest` 已用此原盘私有副本启动（port24790），从实际ELF核符号/入口，无1800s截断。当前仍等待普通Identity MM→MC→Reply→Raw→NodeReady，以及UART/Terminal和RX实际结果；不据离线门关闭M1。

### gen151 Guest 首失败与精确修复

gen151 的实际签名工件与 Native stack/SP proof 已通过（13 roots、inputs_stable=true），但 Guest 在生产入口前停止。`/tmp/scriptos-m1-gen151-first-failure-receipt.json` 记录 `boot_to_pm_active=Err(KernelStatus7)`，`begin_production_generation_into` 返回 7；`commit_production_residents` 和 `start_production_pm` 均未进入，也未观察到 post-enter formal 首个 VU。`native_frame_present=false`，不能据此指定更深层失败原因。对应 init-stop、pm-return、pm-stage events 的 SHA256 均保存在收据中；本轮源码未因该 Guest 观察发生变化。

定位到 Entropy 依赖更新后，kernel 的 `system_assembler_ordinary_bulk_windows_match_root` 仍按旧 dependency mask `164` 核对，实际已批准 mask 为 `228`。Host 实际包产物用例 `actual_m1_package_artifacts_pass_semantics_and_reject_changed_source_window` 首次 RED，返回 `BulkBufferWindowPolicyDenied { root_index: 8 }`，详见 `/tmp/scriptos-m1-gen151-kernel-admission-red.log`。修复在 `shared/system_boot.rs` 定义 `M1_SYSTEM_ASSEMBLER_START_AFTER_MASK`，由 packaging 构造、独立复查和 kernel 精确判断共用；同一实际包产物用例随后 GREEN，1 passed/0 failed，详见 `/tmp/scriptos-m1-gen151-kernel-admission-green.log`。该修复只统一既有依赖 mask 的来源与校验值。

gen151 Guest 使用的是修复前编译的 SystemKernel（SHA256 `c06377ec809e2de233f2a91e3775b7f747c3bab3520d8802038202499419eb61`）。因此需用修复后的源码重新构建并运行 Guest，才能判断该入口拒绝是否消除；当前证据不表示 M1 完成。


### D1 联合工件 gen152 的 MM 实际容量拒绝

gen152 已产出8个新签名普通包，SourceId=`ce5e0b8fb760379c1e8909f40e69a3a3472b189f6776293ff5d7fb7e35c01ed6`、v6 selection1384B，机器Source/catalog及实际Credential分类页已对账。13个根服务均编译成功；原 `prepare-kernels` 返回 `InvalidArtifact { root_index: 1 }`，尚无kernel/HS/签名raw或Guest。日志与首失败收据在 `/tmp/scriptos-m1-d1-gen152-output/logs/prepare-kernels-stderr.txt`、`/tmp/scriptos-m1-d1-gen152-first-failure.json`。

用本次实际host-producer rlib、原Native build contracts及同一MM ELF直接重放 `build_m1_mm_root_artifact`，有/无完整Source6均构建成功；其原plan `memory_page_usage()` 为VA1030/Preserve850/Resident1028，旧MM独立限额均为1024。失败来自随后 `check_minimum_startup_memory` 的原逐根限额检查。SYSTEM/normal的MM ELF逐字节相同，SHA256=`1d0fa424885233b452f1c2bf0fe1e0eb94d368e5948c7a3d4cfd05a8c9fdce6f`；诊断日志 `/tmp/scriptos-m1-d1-gen152-mm-diagnostic.log`。在原 `m1_root_memory` 中只将MM的VA和Resident限额分别调整到1030/1028，Preserve仍1024；gen153重新编译，不能据标量调整认定物理容量或Guest通过。

旧gen149无截断观察已在3576.136s由本任务明确请求保存快照后关闭，非自然失败；本轮同样只观察到UART Namespace permit成功，未捕获UART/Terminal Ready或RX。最终停点为HS `_boot_kernel_trap_entry`，HS计数SYSTEM4068/2724/3376、71槽用/57空不能独自说明进展或根因。原盘SHA256前后仍为25af0f94…c46e23；receipt和寄存器保存在 `/tmp/scriptos-m1-uart-gen149-fresh-main`。


gen153 已通过原 `prepare-kernels`（此前MM实际用量拒绝消除）并生成两侧真实kernel ELF；`assemble-source` 首失败为 `kernel rejected: InvalidPolicy`。实际SYSTEM kernel text2600052/data9152/BSS75055104 bytes，`.bss` 本已是独立RW PT_LOAD，FileSiz0。拒绝来自 `elf_page_template` 将启动包payload上限用于该零文件BSS，以及 `KernelBootstrapPlan` 的同类检查。现仅让 formal-kernel 的零文件BSS保留为原ZeroedPrivate映射，仍由原machine/HS物理placement准入，包source字节上限不变。用实际gen153 SystemKernel作转换回归1PASS，原超大source/过多LOAD预分配拒绝回归1PASS；日志 `/tmp/scriptos-m1-d1-gen153-kernel-zeroed-bss-test.log`、`/tmp/scriptos-m1-d1-gen153-kernel-source-bound-test.log`，首失败收据 `/tmp/scriptos-m1-d1-gen153-first-failure.json`。gen154重建中，当前未取得本批签名raw/HS/栈或Guest结果。已清理本任务gen152两个Cargo target，原工件/日志/诊断可执行文件保留。

### D1 producer gen154–157 continuity

gen154 renewed the approved ordinary SourceId to `66a1e95a2e35bc093feba4b69d99121ac16fc5365735ac5d2d5be263d0720ad8` from its actual eight signed packages. gen155 passed root-profiles but was interrupted by a private fixture worker accidentally changing Root test source during the MM build; the worker restored its edits, and the interrupted build is not counted as evidence. Receipt: `/tmp/scriptos-m1-d1-gen155-build-interruption.json`.

gen156 completed all13 Native roots and both kernels. Final assembly rejected `Profile(LocalKernelSourceMismatch)`: the final SYSTEM Manifest construction omitted the existing ordinary memory profiles already serialized in the pre-ELF kernel input. The final construction now carries the same original rows; exact source equality remains enforced. Receipt: `/tmp/scriptos-m1-d1-gen156-first-failure.json`. Fresh gen157 producer is running; no signed raw or Guest success is claimed for gen156.

### gen157 signed producer and real physical admission

gen157 full producer completed with the original HS static stack gate and all13 original Native root gates PASS. Completion: `/tmp/scriptos-m1-d1-gen157-output/completed.json`; signed artifacts remain in `assembled/`. This proves build/static gates only.

The actual512MiB Guest failed before local kernel entry. A second observation of the same signed artifact records SYSTEM preparation success, NORMAL kernel materialization success, then NORMAL `prepare_resident_arena` returning `BootReservationError::Exhausted`, mapped to private-handoff `InvalidBacking`. Actual two kernel plans plus original Source and resident reservations need at least281×2MiB=562MiB for startup preparation; only30MiB remained for NORMAL's80MiB arena. This is actual rejection evidence, not a timeout diagnosis. Exact GDB return trace: `/tmp/scriptos-m1-d1-gen157-handoff/events.jsonl`; calculation and original first-fit correspondence: `/tmp/scriptos-m1-d1-gen157-handoff-diagnosis.md`.

The same signed artifact was restarted with640MiB and a fresh private disk copy, through original D121 inventory/admission. `/tmp/scriptos-m1-d1-gen157-guest-640m/events.jsonl` has SYSTEM8 Ready and NORMAL4 Ready. Assembler/ordinary Identity/Credential/UART/Terminal acceptance remains pending. No minimum-RAM claim or D1/M1 completion follows from this partial run.

### D2 ordinary producer and approval renewal

gen158 built eight fresh signed ordinary packages containing ABI28, SourceSelection7 support, real Credential Enroll provider loop, Identity first-creation route and Secret console stacks. Actual ELF pages: Credential state `0x37000..0x4f000`, Raw `0x4f000`, Ordinary Identity `0x50000`; Identity Raw `0x28000`. Exact receipts: `/tmp/scriptos-m1-d2-gen158-actual-elf-facts.json`. Checked source creation initially refused unsorted service edges; the host list was corrected to canonical consumer order and the same actual packages passed the original graph/deployment readers.

SourceId=`59306f6609315957272b6e8c7172ae13a5f305f28d893b099ce411d6a02c9353`, length14558, complete selection=`f4f639cd5b997393004224d02abd05454c73979933da455cd7be060ea27b684c`. gen159 independently produced byte-identical six service ELFs and the same source/catalog facts, then refused the stale8654-byte source length left in the independent approval. That value is now14558; gen160/161 的进展如下。Approved facts: `/tmp/scriptos-m1-d2-gen158-derived/approved-value-facts.json`. No signed whole-machine or Guest D2 success is claimed for gen158/159.

#### gen160：SYSTEM MM 启动内存 quota 拒绝

`/tmp/scriptos-m1-d2-gen160-first-failure.json` 记录 `prepare-kernels` 在 SYSTEM `root_index1` 返回 `InvalidArtifact`：实际 MM 使用 virtual/preserve/resident `1047/863/1045` 页，旧逐根上限为 `1030/1024/1028`。原拒绝来自 virtual 与 resident quota，不能由 preserve 尚有余量覆盖。按收据建议仅把这两项上限对齐实际用量（virtual 1047、resident 1045；preserve 保持1024），gen161 重跑完整 producer。

#### gen161：完整离线 producer 完成，Guest 尚在运行

`/tmp/scriptos-m1-d2-gen161-output/completed.json` 列出从 `host-producer` 到 `hivebase-m1` 的42个原 driver calls；`source_inputs_unchanged=true`。Native stack proof receipt 为281628B，SHA256=`fa04eeada9e706ef8d5acdb01265b31203e8b960a214ff0b9e38903715782d77`；签名 raw image 为134217728B，SHA256=`0d7fc157e62a8bda710f3a6f5476897091026978275431fb4cab31bd959d4571`；完整 source SHA256=`560eca8e7df9da6a0426be2f5931e156f371237bc77aca80e2c3dc9f95126091`。`runtime_admission=false`，这些producer结果不表示Guest已准入或运行成功。

Guest `/tmp/scriptos-m1-d2-gen161-guest` 正在运行，当前不记录 Ready、Enroll 或 M1 完成。前序 gen157 640M Guest 由 Root 主动停止；最后单点 BLAKE3 观察不能作为 hang 证据，也不据此推断 Guest 失败。


#### gen161 Guest 实际首失败与 gen162 精确修复

gen161 在 NORMAL bulk 发布时进入内核 trap fail：实际 `scause=2`、`sepc` 相对当前 NORMAL ELF 为 `0x10f30e`，指令为 `unimp`。同一签名产物的新 Guest 在103.091s复现；真实 MM 请求为peer source（request1/profile1，provider reservation=None），Buffer创建、revocation查询和handle签发均成功，原boot profile也已匹配。失败来自随后 `decoded.provider_reservation().unwrap()`，并非容量或权限拒绝。证据 `/tmp/scriptos-m1-d2-gen161-bulk-diagnostic/first-failure.json`；原运行首失败 `/tmp/scriptos-m1-d2-gen161-guest/first-failure.json`。两次失败Guest均已关闭，原签名盘未变。

Root 将peer提交收敛为原BootRoot profile的request-id publication，不创建假reservation；ordinary publication仍使用原真实reservation。独立gen162副本按gen161的749个编译输入逐项核SHA，仅此memory_control修复不同；原批准Native布局和quota未变。完整producer/HS/13 Native栈门再次通过，`source_inputs_unchanged=true`。签名raw为134217728B、SHA256 `2b5d838eb41cf69fdbc3267e4b8923ea9a06f4352f990b2fd89409d8ae130e87`；source SHA256 `792f6193f44e0cf7ce2be8ff7fa2f33570dc95ae842948c947be5addb2fa389c`。产物 `/tmp/scriptos-m1-d2-gen162-output/completed.json`。

新Guest `/tmp/scriptos-m1-d2-gen162-guest`（640MiB、port24803）已启动，观察器按实际ELF补入trap fail自然停止探针，继续原Identity/Credential/控制台/RX门，无固定观察截止。当前仍未据此关闭Guest enrollment或M1验收。后续ABI29/30与D3代码在Root并行实现，不混入这个冻结Guest。已清本任务gen160/161的Cargo target，释放约5.19GB，原产物/日志/诊断均保留。

gen162首次Guest随后在SYSTEM8/NORMAL4 Ready之后，于836.124s自然命中SYSTEM ReadyFailed并关闭；GDB_RC0只表示观察器正常退出，RX仍未通过。原观察器覆盖漏记了公开status/digest，不能从aggregate推断失败服务或错误类别。现以同一签名产物、新私有盘重放 `/tmp/scriptos-m1-d2-gen162-ready-diagnostic`（port24804），只补读实际ReadyFailed公开frame的operation/status/digest及PC/RA；未读取Secret内容。当前已再次到达SYSTEM8/NORMAL4 Ready，等待原自然失败点分类。

同产物重放于840.425s得到operation4/status22及digest `07b957570520b6a673463d6859dd9e658349562045a11809b80ba22e6ece02fb`。它唯一匹配原Assembler Stage13 PackageContent/WrongState；actual GP/NativePC/RA也定位到本次Assembler ELF的fail函数。收据 `/tmp/scriptos-m1-d2-gen162-ready-diagnostic/failure-receipt.json`。本次Guest已自然关闭，原盘不变。

同一gen162实际8包、Source7、catalog和selection的离线完整checker复现 `Error::Body`，精确到 `assembler_catalog.rs` 的Terminal EntrySpecific生产者分支：MM NamedGrant已列入Terminal slot5，但该分支仍只接受UART的Endpoint。修复使该已核slot沿原NamedGrant检查，以独立批准的MM key/interface/rights处理；无新grant、预算或排序范围。相同实际输入随后1 PASS，日志 `/tmp/scriptos-m1-d2-gen162-catalog-repro-green.log`。gen163副本仅此编译输入不同，749项SHA比较见 `/tmp/scriptos-m1-d2-gen163-source-compare.json`；原sort证明13 PASS，完整签名producer重新执行中。


### gen166 Guest：普通 D90 terminal entry，原因未判定

冻结产物 `/tmp/scriptos-m1-d2-gen166-output/completed.json` 的42个原producer calls完成，`source_inputs_unchanged=true`；Native stack proof 281340B，SHA256 `e322d8172fb316fb8df6b88dcffacd561d72091119ac06a64e37a79aa548354a`；签名raw 134217728B，SHA256 `05bd450d67a4fb05f13bae827a29ee4fef944f350c477221c795106606df4998`；`runtime_admission=false`。这仅证明该冻结代离线producer与静态栈门。

原Guest `/tmp/scriptos-m1-d2-gen166-guest` 在 NORMAL Ready4（751.324s）与 SYSTEM Ready8（741.743s）后，于4437.45s停在实际 SYSTEM `formal_terminal_entry`。收据 `/tmp/scriptos-m1-gen166-terminal-diagnostic.md` 与 `/tmp/scriptos-m1-gen166-terminal-static-callsite.md` 将调用点定位到 `finish_formal_ordinary_terminal_after_d90` 的尾部；该公共尾路径可由普通 ProcessExitDeclare、ReadyFailed 或 terminal fatal 进入，因此现存 event 不能判定触发类型/失败原因。未捕获 ReadyFailed、fatal status、Terminal banner或RX，验收未通过。观察器只留了寄存器metadata，Runner没有持久化GDB rc；QEMU由runner清理时收到SIGTERM。原盘SHA前后未变。此代不是最终ABI32 Guest，不能据此替代新ABI32观察或声明Guest成功。


### 2026-10-26：原 Audit 批次复用 RawStore 对象容量

241 原Guest自然终止于SYSTEM Audit的`ProcessExitDeclare(status=22, reason=11)`。实际Native GP/PC对应本代Audit ELF，stage11唯一来自Seal前`preseal_session`的`PhysicalCapacity`。SYSTEM8/NORMAL3、尚未登录。最新合法anchor为generation955/session2，63MiB store可分配余量82页，低于原完整批次112页；初始盘余14113页。终态/盘保留 `/tmp/scriptos-m1-d3-gen241-guest`，摘要 `/tmp/scriptos-m1-d3-gen241-terminal.json`。

从Audit Head沿链验证412个完整对象/批次，40788条记录全部来自本次session2；payload共26836032B。Assembler仅12次ReadObjectRange，Package666次，RawStore→Block36156次；未解析parent归属，不把全部Block计为维护。统计 `/tmp/scriptos-audit-batch-scan.log`。据此撤回本轮Assembler窗口候选的全部产品/测试/profile改动；243在Guest前因候选被替代而SIGINT停止producer（exit130），不计成功/自然故障。242两失败轮和243的已退出target共清理约6.36GB，输出与日志保留。

原64KiB批次仅承载99条记录；现在批次上限直接复用RawStore既有256KiB对象容量，399条/261936B，仍使用原64KiB独占window分四段。原2048-record spool、创建序、wire字段、owner、磁盘容量、Seal/Head/CAS/精确Ack不变；RawStore和Audit沿同一原函数计算完整批次物理下限（63/1023 segments为160/206页），没有另加门。原增量Verifier跨四段恢复完整对象，不建新副本。全局维护预约/持续净回收仍不由这个局部修复代签。

Audit persistence定向21项通过 `/tmp/scriptos-m1-audit-object-batch-host.log`；原sort13项通过 `/tmp/scriptos-m1-audit-object-batch-sort.log`。后续仍须实际新generation/Guest→Source→普通launch→登录/Shell。M1/B3/B4保持开放。

Codec定向8项与RawStore整批下限2项通过，日志分别 `/tmp/scriptos-m1-audit-object-batch-codec.log`、`/tmp/scriptos-m1-audit-object-batch-floor.log`。gen244最终源码冻结 `/tmp/scriptos-m1-d3-gen244-work`，原producer session76902，输出/日志 `/tmp/scriptos-m1-d3-gen244-output`、`/tmp/scriptos-m1-d3-gen244-producer.log`；继续点 `/tmp/scriptos-m1-d3-gen244-continuation.json`。独立后续债务：旧packaging `qemu_system_source_fixture` 在冻结241基线上返回Fixture，exact失败日志 `/tmp/scriptos-m1-raw-window-baseline.log`，未混修。

244完整producer exit0，原57 calls/source_inputs_unchanged=true，Native receipt PASS13/inputs_stable=true；raw SHA256 `a8737edbabc9dab26a21d0f46c656f8b1e4938d312f8e60ad97da8082a8fb800`。同代独立HS proof通过，启动124016B、trap99936B，原131072B上限未改。单独prepare-only exit0后启动原交互Guest session31321，runner15466/QEMU15628/GDB15933，port24844；尚无新Source/登录/Shell成功事实。producer/proof消费者全部退出后清理3292532719B target，工件/proof/log保留。

244原Guest已观察到实际399-record/261936B batch及durable Audit Head。第一次只读磁盘取样anchor147/cursor11481088，10个合法batch共3990记录；第二次anchor183/cursor17440768、26个合法batch共10374记录。日志 `/tmp/scriptos-m1-d3-gen244-audit-progress{,-2}.log`；该检查不代签持续净回收。诊断target退出后清理206413345B，保留原reader binary。原Guest在2227.061s进入RuntimeAssemblyOwner prepare、2229.856s进入原Assembly持久化、2253.679s进入初始Selection持久化，2291.202s SYSTEM第9个Ready成功；NORMAL仍3，普通Source/用户交互未验收。同代实际ELF只追加三个一次性PC路标，不改产品或门；原Guest继续。

244第一轮在2508.249s自然终止于SYSTEM Assembler `WrongState22/Assembly14`，此前2508.192s有原MM MemoryControl op6的bulk publication entry；公开回执不足以判断窗口、Heap或RuntimeOwner分支，不提前归因。原终态 `/tmp/scriptos-m1-d3-gen244-terminal.json`，原签名盘未变，运行私盘与所有日志保留。相同完整签名产物已单独prepare后启动第二轮Guest `/tmp/scriptos-m1-d3-gen244-second-guest`，session51799、runner34336/QEMU34353/GDB34358、port24845；仅修外部observer误用vsscratch的返回过滤条件，并在SYSTEM9后记录原Assembler→MM公开调用/结果和fail_ordinary的caller PC。无产品补丁/新重试或接受门；M1保持开放。

沿原op6路径核对发现确定的生产不一致：gen244 actual SYSTEM Assembler blueprint `direct_dependency_mask=228`，producer/BootGeneration使用 `M1_SYSTEM_ASSEMBLER_START_AFTER_MASK`（含Entropy），`MemoryControl::validate_bulk_provider`却仍比较旧164，故实际普通MM window必被OperationDenied。原测试夹具也用旧164。先仅把夹具切到当前常量，同exact用例真实red：预期Ok、实际OperationDenied（`/tmp/scriptos-m1-mm-window-dependency-red.log`）；只将产品旧表达式改用同一现有M1常量后，原用例及其拒绝对照green（`/tmp/scriptos-m1-mm-window-dependency-green.log`）。不加新名单、权限、窗口、budget或fallback；不据此代签244具体Guest错误的完整传递，旧诊断轮继续取得原回执。新245源码冻结 `/tmp/scriptos-m1-d3-gen245-work`，完整producer session94670运行，日志 `/tmp/scriptos-m1-d3-gen245-producer.log`；M1继续开放。

245原producer完整exit0：57/source_inputs_unchanged，Native PASS13/inputs_stable；raw SHA256 `6564d5bca3262430593be833a60be03b528d29c1df87025bb7f4f62b89d26f6b`。独立HS栈通过 `_start124016`、trap99936（上限131072），prepare-only通过。实际Assembler ELF仍为同一`a715765d...`，旧offset诊断仍绑定同一已核ELF。新Guest session79177，runner60853/QEMU60879/GDB60889，port24846，目录 `/tmp/scriptos-m1-d3-gen245-guest`。producer/proof消费者退出后清理3292532722B target。旧244第二轮仍自然运行，在2466.451s再次达到SYSTEM9，并启用本轮MM公开调用回执观察；尚未取得其具体失败回执。

244第二轮在3561.203s捕获原MM op6 Native公开返回`[7,0,0,0]`（OperationDenied），3561.335s Assembler收到MM公开48B Failed envelope/status2（NotAuthorized），3561.336s进入实际fail_ordinary，caller offset0x195ce，随后原ProcessExitDeclare `WrongState22/Assembly14`。该因果链与旧mask164拒绝actual228的静态缺陷一致；收据 `/tmp/scriptos-m1-d3-gen244-second-terminal.json`，原signed raw未变、Guest自然停止。诊断器曾在全部Assembler ecall暂停，后改为实际普通delivery finish_frame入口才启用公开MM探针，未改产品/门。245候选继续运行，尚未代签修复后的ordinary或交互成功。

245运行中只读扫描原私盘：anchor199/cursor20254720，34个合法batch/13566records，Head sequence199；日志 `/tmp/scriptos-m1-d3-gen245-audit-progress.log`。独立有限只读复核未发现399record分段/末段、原floor/sort或SYSTEM/NORMAL dependency对应的阻塞问题；这仍不代签A3持续净退款或M1用户闭包。

245在2547.164s进入owner.prepare，2549.753s Assembly persist，2570.628s initial Selection persist，2603.819s SYSTEM9成功。2805.351s 原MM op6公开返回Success及8192B普通window；Assembler实际TakeResult接收56B/window，旧mask缺陷的Guest修复已证实。随后普通Begin Header(op14)返回provider InvalidRequest1，后续Query(op15)同样InvalidRequest1；2816.169s fail_ordinary caller offset0x14018，2816.183s自然ProcessExitDeclare WrongState22/Assembly14。收据 `/tmp/scriptos-m1-d3-gen245-terminal.json`，原signed raw未变，NORMAL仍3，无ordinary StartCommit/登录/Shell。拟延后Identity restore探针的live脚本在Guest自然退出后才写入，未执行、已删除；不记为产品或观察行为变化。继续定位新普通wire拒绝，M1保持开放。

245的Query若进入handle_ordinary且无Header应由ordinary_index返回StaleRequest3，不能直接解释实际InvalidRequest1；有限只读复核未发现当前Native Query encoder与shared decoder的字段冲突。相同原signed产物已prepare-only后重放 `/tmp/scriptos-m1-d3-gen245-second-guest`，port24847，session66099、runner90621/QEMU90638/GDB90639；仅在SYSTEM9后于actual MM decoder入口读取原RECEIVE_BUFFER中的首次op14/15公开wire，固定original acceptance gate不变。外部MM ecall探针延至actual finish_frame，Identity/Credential恢复识别延至actual start_prepare，关闭已过期可选Source6 marker，减少无关暂停。当前无新产品补丁或成功声明。

继续核对修正前述Query定位：MM的record_validate_refusal/ordinary_response会把首次MemoryControl Validate的InvalidRequest保留并由Query重复返回，因此Query1不能单独证明decode拒绝。245第二轮追加原MC op9公开15-word descriptor与Native返回，以及只在首次Validate期间启用的actual Kernel代码分支路标，均不读私有Rust layout/秘密；另取原Assembler公开264B Header Snapshot输入。

发现独立确定的生产期限矛盾：原narrow_system_target返回short rpc_end和原held_end，RuntimeAssemblyOwner保留launch.end供Header、held_end供初始plan；kernel preflight_ordinary_creator_header却在已有same-epoch/outer_end<=scope.deadline之外额外要求SYSTEM两期限完全相等。真实原LA fixture中held90/Header90通过，而held90/Header80返回StalePermit的red见 `/tmp/scriptos-m1-mm-header-deadline-red.log`。只删除该额外相等clause后，同一新用例及Header91/错epoch拒绝green，`/tmp/scriptos-m1-mm-header-deadline-exact-green.log`；未增加deadline/授权/budget。host沿既有32MiB测试thread栈运行，不改Native/HS预算。原creator相关95用例93通过，2项均在transfer fixture491 CapacityExhausted，已在原冻结245基线逐项复现（`/tmp/scriptos-m1-mm-header-baseline-{permit,capability}.log`），不混修。复核子任务退出后清理其独占baseline target约1.4GiB。

246编译输入已冻结 `/tmp/scriptos-m1-d3-gen246-work`（2213文件/46506481B），完整producer session83175，日志 `/tmp/scriptos-m1-d3-gen246-producer.log`，继续点 `/tmp/scriptos-m1-d3-gen246-continuation.json`。该静态期限修复尚待真实Guest；不先代签245失败的具体MC分支或M1完成。

246原producer完整exit0：57 calls/source_inputs_unchanged，Native PASS13/inputs_stable；raw SHA256 `b90a1c5c07387d07d0785b3e5fdd41d342e13b548e70241bfc9c1366cd973ddb`。独立HS栈_start124016/trap99936通过，原131072B上限不变。实际Assembler和MM ELF与245逐字节相同；外部Native诊断仍绑定原已核ELF，Kernel符号由246实际ELF重新导出。prepare-only通过后启动246原交互门 Guest，session32532/port24848、目录 `/tmp/scriptos-m1-d3-gen246-guest`；追加首个普通Validate公开Native回执及同一实际返回PC的后续error-only metadata，不读私有布局。所有producer/proof消费者退出后清理3292532904B target。旧245第二轮仍在运行，尚无其首次Validate回执；246未声明用户执行或M1成功。

245第二轮于2244.86s SYSTEM9成功，2396.783s普通bulk publication再次Success，2397.038s取到真实公开264B Header Snapshot输入，2397.336s MM收到op14规范wire（inline2/descriptor3/attachment1）。随后在actual Kernel ordinary creator dispatch入口，外部探针误在kernel vsatp读取MM Native CONTROL_WORDS GVA而触发GDB memory error，runner正常清理；此轮是观察器错误停止，不计新的自然产品失败、Validate返回或auth分支证据。收据 `/tmp/scriptos-m1-d3-gen245-second-terminal.json`。Header已经过MM解码/登记并到达原MC调用，因此前述“Query必为decoder拒绝”的推断撤回；246候选保留运行，其ControlWords读取仅在actual MM Native返回PC执行，未受该Kernel读取错误影响。

后续既有用户consumer的独立检查项（未混入246）：EnvironmentView phase9由原wire发送两个Borrow（Header Buffer及Environment ServiceReference），shared policy/MM消费已支持；Kernel authenticate的计数/唯一Borrow选择，以及ipc_core NoBulk形状、零长度phase9与endpoint-backed ServiceReference预览尚未齐备。仅记录明确下一段主链缺口，不新增实体/名单/预算或改该冻结候选。

EnvironmentView9的已有码consumer闭环已局部修复：真实Native encoder/EndpointArena ServiceReference/InvokeStart均先成功发布，原bounded Receive却以UnsupportedOperation拒绝，red `/tmp/scriptos-m1-env-view-receive-red.log`。Kernel复用原phase attachment-count helper、将原control Borrow选择器收窄为唯一Buffer，原NoBulk接收允许phase9的双Borrow/零长度，并沿既有Namespace+control的同一预览路径由EndpointArena验证ServiceReference revocation；没有新protocol/state/queue/owner/预算。真实Receive+Reply正例及原SourceMove/chunk邻近3个exact用例通过 `/tmp/scriptos-m1-env-view-receive-review.log`。新case内真实revoke发生在prepare后，provider table snapshot未变但原revalidate拒绝且没有旧Borrow交付；随后abort、原Cancel和Close使pending归零，最终1项green `/tmp/scriptos-m1-env-view-receive-final.log`。Namespace邻近filter在当前c4-only配置选中0项，不能记PASS。此改动不在仍运行的246冻结产物中。

247源码冻结2213文件/46523400B，完整producer session83274，目录 `/tmp/scriptos-m1-d3-gen247-{work,output,target}`，日志 `/tmp/scriptos-m1-d3-gen247-producer.log`，继续点 `/tmp/scriptos-m1-d3-gen247-continuation.json`。246仍在原Guest主链，未以host EnvView证明代签真实登录。独立后续测试债务：shared M1 client-contract用例仍期待旧normal操作行，实际production两侧已用同一M1_MM_ASSEMBLER_OPERATIONS，未混修；单个历史公开Kernel PC/RA落在boot_mm_handoff_digest→blake3 update，只是性能线索，未据此改不变量检查或宣称瓶颈。


246在2569.482s达到SYSTEM9；2714.958s首次普通Header Validate实际Native公开返回`[0,1,1,0]`，随后body帧成功，2770.695s进入实际start_prepare。期限修复已获Guest证据。2771.231s命中SYSTEM unexpected fatal，`scause=2/sepc=0x5e64fcb32/stval=0`；外部观察器在fatal handler入口停止并由runner清理，不能称整机已完成D90自然关机。该现场尚无原Native savedGP/入口代码，不推测具体程序或unimp原因。收据 `/tmp/scriptos-m1-d3-gen246-terminal.json`，原signed raw未变，无ordinary NodeReady/登录/Shell。

247完整producer57 calls/source_inputs_unchanged、Native PASS13/inputs_stable，HS `_start124016/trap99936`通过（原131072B上限不变）；signed raw SHA256 `460450c46a3cd2291790f88f527e19b5653c31441075fd6c92d88896e3390b1f`。prepare-only后原Guest已启动，目录 `/tmp/scriptos-m1-d3-gen247-guest`、session80986/port24849；实际ELF绑定探针将仅取首普通frame的PC/GP/SP/RA、原入口64B可执行代码和fatal的架构保存寄存器，不读私有Rust layout或secret。原acceptance gate不变。producer/proof退出后清理3292535713B独占target，工件和日志保留。M1保持开放。


原ignored真实产物用例已对齐本代assemble-source的13包完整catalog输入、selected source forest的publication范围、Identity实际Credential+Terminal双client配置和原Identity Raw policy行；测试仍留在原MM ordinary test区。重命名`actual_source13_loader_entry_and_identity_geometry_match_producer_inputs`，实际247签名输入exact ignored 1 PASS（`/tmp/scriptos-m1-gen247-mm-loader-green.log`），旧接线red为`Err(Input)`（`/tmp/scriptos-m1-gen247-mm-loader-red.log`）。新分支核loader checked code Source与本代ELF逐字节相同，原placement的entry page与实际PT_LOAD文件字节/zero tail相同；保留原Identity 4KiB Raw页几何检查。此证据止于host checked placement，不代签实际Source custody/PTE/StartCommit或Guest入口执行。产品未因该用例另改。


247在2650.329s进入Assembly persist、2674.262s initial Selection persist，2721.723s SYSTEM9成功；2889.909s普通Header MC实际返回`[0,1,1,0]`。2936.879s首普通frame的PC=`0x1ee4cf9000`/GP0，原入口64B唯一匹配本代service-loader ELF（SHA256 `c3481a7fba52453a90086d6208315853f502c4488b7340bc0d85a81eec547ef6`）。入口公开a0/a1/a2为startupVA/508/2；头为SOSSTRT1/ABI2/header128/NoEnvironment/argv1/entry-contract[78;16]/absent provisioning，未读argv或provision内容。2936.902s fatal保存PC=`base+0xb32`、GP=`base+0x800`、RA=`base+0x1d2`、cause2/value0。本代ELF caller1d2对应ReadClient::step错误返回分支；b32是entry_contract_failure的零编码unimp，llvm-objdump默认省略零段。前述仅枚举显式unimp所得VFS线索撤回，实际身份为loader。收据 `/tmp/scriptos-m1-d3-gen247-terminal.json`；原signed raw未变；外部observer在fatal handler之前停止，不代签D90/登录。

同一247签名产物已prepare-only后重放 `/tmp/scriptos-m1-d3-gen247-second-guest`（port24850/session91209；runner67842/QEMU67876/GDB67943），只在实际loader入口后记录其原3个ecall site的公开寄存器请求/回执，不读secret或Rust私有状态、不执行额外产品RPC，原complete接受条件不变。待确定ReadClient的具体失败step。

Native DescribeGrant构造/roundtrip exact新增用例1 PASS（`/tmp/scriptos-m1-native-namespace-describe-grant.log`）。既有真正Namespace factory→StartCommit→调用/接收/终态用例需要source-caller-host；两处已有Host夹具机械补入timebase_frequency和ordinary_staged_clock的新参数后可编译。32MiB Host thread栈溢出；仅以256MiB Host线程栈运行同exact用例1 PASS（`/tmp/scriptos-m1-dynamic-namespace-read-256m.log`），未改Native/Kernel/HS栈预算。再加入Native实际slot1/gen1完整raw-handle契约断言后，同exact1 PASS（`/tmp/scriptos-m1-dynamic-namespace-read-slot1.log`）；这些Host机制结果不代签真实loader syscall成功。


进一步核对caller1d2的后续分支：除step外层Error(1d4→b32)，读取完成后的非Ok NamespaceStatus也在1de→b32且保留相同RA。故当前结论收窄为“loader configuration read失败”，不能单凭RA断言step本身Err；同代第二轮公开请求/回执探针继续区分这两种情况。主收据和继续点已修正。

### 2026-10-26：同一 gen247 第二次 Guest 定位首次 Namespace Read 失败

第二次实际 Guest 在 SYSTEM9 accepted（2805.078s）、ordinary start_prepare（3082.362s）后进入同一 service-loader ELF（SHA256 `c3481a7fba52453a90086d6208315853f502c4488b7340bc0d85a81eec547ef6`，3097.732s）。原公开 DescribeGrant 返回 `[0,9223372037764394987,1,0]`；path28B 和 descriptor120B Snapshot 均成功。首次 Namespace Read InvokeStart 携带相同长期截止时间，公开返回 `[8,0,0,0]`（DeadlineExceeded）；实际 ELF 的 +0x1d4 分支证实为 ReadClient::step 外层 Error，而非已完成的非 Ok provider response。Kernel 既有 invocation 规则拒绝超过 maximum_call_ticks 的 RPC，该 Namespace 窗口为100_000_000_000 ticks。随后 loader +0xb32 unimp，观察器停在第一个 terminal fatal handler 入口，尚未执行 handler/D90。

本次修复沿用 DescribeGrant 第三个返回 word，将实际授权截止时间与 Kernel 根据当前 now 和既有单次窗口计算的调用截止时间分开。Read/Control cursor 固定使用后者；UserClient lease_end 保持前者。没有添加 Clock capability、操作、调用阶段或重试，也未扩大窗口。此时修复尚未取得新 Guest 通过证据。

外部 receipt：`/tmp/scriptos-m1-d3-gen247-second-terminal.json`；公开事件：`/tmp/scriptos-m1-d3-gen247-second-guest/events.jsonl`。原签名 raw 前后 SHA256 均为 `460450c46a3cd2291790f88f527e19b5653c31441075fd6c92d88896e3390b1f`；QEMU/GDB 已关闭。登录/Shell、持久化恢复与完整 M1 均未通过。

Namespace 调用期限修复的 Host 回归：真实 `source-caller-host` Namespace case 先 red（旧 Kernel `[0,1800,9,0]`，期望 `[0,1800,9,1800]`，1 failed），修复后 green（1 passed，88.92s），覆盖原 factory、StartCommit、Read transport、provider Reply 与清理。仅 Host fixture 使用既有256MiB测试线程栈，不改变 Native/HS 栈预算。另 Native `read_and_control_cursors_keep_bounded_call_deadline_through_terminal_wait`（1 passed）逐阶段验证两个 cursor 用短 E；Shared reply codec（1 passed）确认 held end/call end 分离；Shell action（4 passed）保留 held lease 语义。日志分别为 `/tmp/scriptos-m1-namespace-call-deadline-{red,green}.log` 与 `/tmp/scriptos-m1-namespace-bounded-deadline.log`。gen248已冻结2213文件、46,544,573B，producer执行中；以上仍不是 Guest 或 M1 完成证据。

gen248 在 root-profiles 原独立 Source 批准门拒绝旧身份，未生成 completed/Native13 或启动 Guest。同轮原 host `derive-service-inputs` 成功；247→248 的13项ELF-magic输入中仅 consumer、ready-reporter、service-loader、shell 四项变化，另外9项不变。派生 SYSTEM Source仍30007B、owner limits和七实例顺序不变；NORMAL Source15323B及selection/facts逐字节相同。Catalog仍1994B、store不变。只更新原SYSTEM Source ObjectId/complete SelectionId和Catalog ObjectId/commitment及catalog bytes：SYSTEM Source为`1e3631eed0a6144a550ebbcc583ba4cd2a2f01215b1ab7ece5e6937122016379`，selection为`d79f885cec2b85ad0e767c27ad68c8ec01c3136b9eb627d824c76c5b0cd92b3d`；没有limits/grants/trust修改。复核与renewal见 `/tmp/scriptos-m1-d3-gen248-{derived-inputs-review,source-approval-renewal}.json`。失败248独占target1,622,945,483B已清理，产物/日志/冻结输入保持。gen249重新冻结2213文件、46,545,443B并执行原完整producer，不续签失败248。

gen249 的57步生产构建已至 hivebase-m1；随后 Native Stack/SP 原门在 SYSTEM MM 拒绝已变化的 `mm_registry_ordinary.rs` 全文件指纹，故249没有completed、Native13通过或Guest。247→249四处pin逐项复核：MM/trap变化仅Host测试，Shared DescribeGrant增加标量call end，Native两个cursor改用该值；没有排序元素、key、count、递归边或预算变化。仅续准原4个全文件hash，原脚本13 tests通过。receipt `/tmp/scriptos-m1-d3-gen249-sort-reaudit.json`。

同期确认默认图容量：SYSTEM9 BootRoot、selected loader、常驻ready-reporter以及UART/Terminal/Identity/Credential共15个常驻进程；可选app仍会启动，瞬时可达16。原生产表14槽、Ready不释放进程；reporter源码Ready后永久Yield，因此先前“演示节点可能自然退出后让位”的假定不成立。默认M1图现在只保留四个交互必需服务（IDs3/4/5/6）与原依赖(4,3)/(4,6)/(6,5)，去掉演示Node1/2及(2,1)依赖。Source/Catalog仍保留原13个包，用于后续真实corpus证据；不调整进程表、owner limits、资源或权限。Blueprint parser本就允许递增的稀疏ID，LoaderRun按ID查找。原249实际配置经原public codec解析得到6个节点，外部断言最小核心图red；后续用250实际seed复核green。该变化明确缩减默认seed，不声称与演示图行为等价，也不把缺失的/deps运行证据算作完成。

gen250 原完整producer57 calls完成，`source_inputs_unchanged=true`；Native Stack/SP PASS13且inputs_stable。独立HS证明 `_start=124016`、trap=99936，capacity仍131072。原public ConfigurationRecord/ServiceBlueprint codec解析250实际seed，四个必需核心节点及三条原依赖green（`/tmp/scriptos-m1-default-core-graph-green.log`）；13项ordinary ELF与249逐字节相同。稀疏IDs3..6已从shared parser、Native loader、Assembler Runtime/Namespace的实际ID查找路径复核，无id-1索引假定。

250签名raw SHA256 `0bcbf495c0aa58e24a1cbbb9c83921b05d12fd152a3fe336fdea18f960b9f333`。loader ELF为`97a0177d9f4190473d28205cb50a1c4001c8d06eaec6a29db5a9dc8c512a3c86`，实际ecalls10156/11804/14868；MM ELF新hash但public buffer/decode仍由实际符号重提取，Kernel普通MemoryControl入口重提取为500368。外部观察器的Assembler三个诊断入口同样来自本轮实际符号，不沿用旧硬编码地址；原验收条件不变。实际Guest已启动（`/tmp/scriptos-m1-d3-gen250-guest`，port24851），此时仅观察到SYSTEM placement；尚无Namespace Read、核心Ready或登录/Shell通过证据。

250第一次实际Guest在606.849s进入SYSTEM runtime_stop，SYSTEM7/NORMAL3之前已Ready；尚未到loader，不能用于验证新的DescribeGrant语义。实际Kernel base0x5384d000，RA相对0x1a6516，对应 `formal_runtime_dispatch_rust+0x502`，是入口硬件/保存帧比较的共用失败出口；MM Native sepc相对0x597b8属于 `invoke_anonymous_memory_control`，公开目标MemoryControl/op7（TransactAnonymous）。该操作尚未分派，不能将共用stop归因于匿名事务拒绝。具体失败条件未被第一次观察器记录，不改产品或放松条件。原签名raw前后SHA不变，QEMU/GDB已清理；receipt `/tmp/scriptos-m1-d3-gen250-terminal.json`。只读磁盘扫描曾验证Head143、8批/3192条Audit记录，不证明净回收。

同一250第二次Guest已启动（`/tmp/scriptos-m1-d3-gen250-second-guest`，port24852）。额外观察仅在实际MM Anonymous ecall时临时启用Kernel入口比较指令的寄存器探针，绑定本轮KernelSHA `196679583bb65408dbd6b2d896982edd2bf7198369bd595fd0afca9fd97b7e67` 与实际MM ELF，不读取私有Rust对象/栈布局，不增加产品调用或改验收门。目标是区分实际失败的比较；尚无修复或通过证据。

250停点归因修正：读取完整 `formal_runtime_dispatch_rust` 反汇编后发现0x1a650e的stop出口被36处分支共用，包含入口核验前后的其他条件。此前仅根据RA及邻近比较将其定位为硬件核验失败、并判断尚未分派，证据不足，撤回该具体归因。首次实际Ready为SYSTEM8（599.719s）/NORMAL3，stop发生于606.849s；MM/op7仅是当时公开请求，不等于事务被拒绝。第二次已越过首次停点，至少1450次实际MM Anonymous入口硬件核验通过，尚无该错误复现。

第二次同Guest于778.898s额外启用36个真实共享stop前驱指令的寄存器比较观察，限制在MM Anonymous实际ecall至Native return之间；不读私有布局、不改产品。脚本及地址列表已保存到 `hardware-stop-exit-conditions.py` / `stop-exit-branches.json` 并接入observer.py，当前运行经原live-probe机制加载后继续。任何复现需由具体taken branch区分，不能用共用RA推断原因。

250第二次Guest取得实际新进展：SYSTEM9于2463.148s accepted；同一新loader于2691.657s真实进入。DescribeGrant公开返回 `[0,9223372037683034467,1,126501512680]`，实际held end保留，第三word为短call end；后续三个NamespaceRead各自固定该次E，Start/Wait/TakeResult/response ReadControl/Close均成功，接受480/480/100B，第三次EOF=true，共1060B配置payload。op4 Handoff也以providerSuccess返回epoch10，并已Close Invocation。因此授权期限/RPC期限修复已有Guest证据；这不是登录或M1完成。

随后真实LaunchNode op6请求node3 UART已Start成功，在等待结果时Assembler于2875.815s ProcessExitDeclare status22/reason14。实际ELF caller相对0x14018位于run_selected_launch+0x5e98；附近循环对State1..4继续、5/6终态，符合原Cancel恢复循环，不能据此推断最初Header或哪一业务阶段失败。旧MM公有trace40条在首loader传包已用完，故最初node3失败reply缺失。第一次250共享stop未在第二次复现；没有失败硬件比较或taken共享stop分支记录。原签名raw保持，QEMU/GDB已关闭，receipt `/tmp/scriptos-m1-d3-gen250-second-terminal.json`。

同一250第三次Guest已启动（`/tmp/scriptos-m1-d3-gen250-third-guest`，port24853），不改产品。外部trace在真实node3 Launch请求时重新开启原MM公有请求/结果，并覆盖该节点后续全部帧；额外捕获原Header264B Snapshot和MM Snapshot120B descriptor→MemoryControl9公开返回的对应关系，均在Native上下文读取ABI数据，不读私有Rust布局/credential payload。目标是保留最早拒绝或失败，暂不扩大64轮询、资源预算或新增校验。

250第三次Guest在2946.400s取得SYSTEM9 Ready（NORMAL3为148.274s），3186.193s实际UART node3 LaunchNode Start受理。定向MM探针已开启，但截至3709.124s未记录该节点首个MM帧。随后临时live-probe迭代混合workspace的root_frames，在当前SYSTEM地址空间读取另一个workspace不可访问的地址，观察器报错并退出，runner清理Guest。这是本轮诊断工具错误，不能当成OS终态或UART失败，也没有验证第二轮的取消故障。原签名raw SHA前后保持`0bcbf495c0aa58e24a1cbbb9c83921b05d12fd152a3fe336fdea18f960b9f333`，QEMU/GDB已关闭；收据`/tmp/scriptos-m1-d3-gen250-third-terminal.json`。下一轮同签名产物从node3开始记录Assembler公开调用target/op/deadline/epoch和返回status，不再迭代跨workspace帧。

250第四次Guest（port24854）复现产品失败：SYSTEM9于2745.026s Ready，loader于3060.171s实际进入，node3 UART于3063.458s启用定向记录。Header request292/launch2在3611.844s的transport成功，但公开result envelope的provider status为5 CapacityExceeded；随后request293..356共64次Query均为provider3 StaleRequest，3619.382s退出22/14。因此此前按相邻机器码推测为Cancel循环应以本轮wire证据修正为“Header未建立MM操作后的Query恢复耗尽”。本轮未进入creator MemoryControl。Header五段长度分别1994/688/30007/1762610/128B。原签名raw前后SHA保持，QEMU/GDB已关闭；收据`/tmp/scriptos-m1-d3-gen250-fourth-terminal.json`。观察器3469.879s已收敛到实际ELF的共享invoke ecall（371992）及其返回和失败入口，前40个实际MM调用均来自该点；Kernel公开MC观察保留，验收条件未改。

代码核对发现已Transferred的loader操作仍持有五段输入Vec，新Header又在退休旧操作前预留五段容量。4MiB原MM arena内的重复构造输入是容量峰值的直接候选；但本轮未记录ordinary_header具体拒绝分支，仍不能从status5单独排除slot选择失败。最小修复在已知成功的`record_prepared_publication`后释放五段输入，保留Header、请求/creator、Source实际句柄和原布局元数据。发布前输入仍保留，Source Close仍由原终态清理执行，MM堆和所有预算不变。

该释放契约的独立owner回归先red（旧实现容量[2,2,2,2,128]而期望0），后green1 PASS；覆盖错误key回执不释放、成功后释放及Source/Header/creator保留。三个相邻回归（exact Header replay、容量拒绝保留前驱及未知记录、首次Validate拒绝本地barrier）各1 PASS。原sort脚本13 tests PASS；仅按已审查的固定五Vec释放路径更新MM源文件fingerprint，sort/count/递归与栈预算均未扩大。先尝试的旧device-target夹具在`assembler_catalog_tests.rs:1461`的已有签名Manifest输入处失败，尚未运行到释放断言；相关临时断言已撤回，没有改旧夹具，本次不能用它证明目标授权。真实UART及后续交互仍待新签名Guest验证。

250独占Cargo中间目录已在所有生产构建/静态证明完成、确认独立产物无回指且没有进程引用后清理3,292,527,587B；原output、freeze、四次Guest与收据保留。

gen251已完成内容/profile/seed与九个SYSTEM及四个NORMAL Native root编译，但原prepare-kernels以SYSTEM root1 InvalidArtifact拒绝，未生成completed、Native13/HS或Guest。现有Root ELF validator对250/251 MM ELF均通过；实际RootImagePlan用量从1653/1453/1651变为1654/1453/1652（virtual/preserve/resident）。text为0xbfbf2→0xc0280，跨过0xc0000页边界，192→193页；LOAD数量、无relocation、4MiB heap形状和RW memsz不变。原`m1_root_memory`的MM记录恰等于旧用量，因此被`check_minimum_startup_memory`的原fits_within拒绝。按实际产物仅修正MM virtual/resident各一页，preserve1453、4MiB堆、stack和运行期资源窗口不变；不复用失败251作完成代。诊断`/tmp/scriptos-m1-gen251-mm-root-diagnosis.txt`与原validator harness保留，随后以新252生成整套产物。

gen252冻结2213文件/46,558,175B；原57步producer全部通过且source_inputs_unchanged=true，Native13 PASS且inputs_stable；独立HS _start124016/trap99936通过原131072B容量。包/Source独立批准无变更。签名raw SHA256 `cb7892af659a48a0a3d620bc4a45d18d58f7d80f434fe0e8f158756e23c068f4`；MM ELF `a79d7557e1e5d99363879d14ecf691564343f9038724f6f6d685493553006db0`，SYSTEM Kernel `2dff46b7c4f1bdc6a63cab67c3c0c1bd67230d3f2c1ec6959668a83c5e75536e`。实际Guest已在port24855启动（`/tmp/scriptos-m1-d3-gen252-guest`，session61025）；本轮仅保留新实际ELF共享invoke的MM探针和公开MemoryControl/Header跟踪，不复用250的guard指令地址或静态Source reader基址，原验收条件保持。此时尚未验证UART/登录/Shell，M1仍未完成。失败251独占target也已确认无引用后清理，诊断和产物保留。

### 2026-10-26：gen252 UART Header 通过，定位 PM Namespace Close 漏接

252 SYSTEM9 在2432.049s Ready（NORMAL3在142.573s）。UART node3 的 Header 已建立 creator key2，2836.182s MemoryControl Validate 实际返回 `[0,2,1,0]`，随后构造和 Prepared 交付继续成功；因此释放 Transferred 构造输入的修改已越过250的 Header CapacityExceeded 现场。2885.899s Assembler 向 PM 发出 StartOrdinary，尚无 UART/Identity/Credential/Terminal NodeReady。

后续直接以实际 PM ELF（`84cc0180627692a27d5cc64a7d937be530d318ec7a26487d351d5f8da91bd00e`）代码指纹绑定公开 Native invoke，观察到 PM 反复对 Namespace 调用 MetaClose，返回 `[5,0,0,0]` UnsupportedOperation，然后 Yield 并重试同一调用。调用者 RA 相对0x1d42，位于原 serve_ordinary_starts。原始 Start 进入失败清理的原因尚未捕获；不能把关闭接线修复等同于启动成功。已诊断停止此 Guest，QEMU/GDB关闭，原 signed raw 前后 SHA256 保持；收据 `/tmp/scriptos-m1-d3-gen252-terminal.json`。

实际代码有两个接线缺口：PM独立 capability dispatcher 未路由 Namespace Close，落入 basic dispatcher 的 UnsupportedOperation；现有 Namespace Close 的 content identity gate 也明确排除 PM。最小修改只在 PM dispatcher 接入原 Close leaf，并在该 leaf 对实际当前 PM 复用原 PM 身份证明及执行 tuple 比较，普通调用者仍走原 content gate。descriptor、当前进程 handle table、Namespace release 与 table.close 都复用原实现；未开放 PMTerminalOnly 的额外操作。

真正九根 Host runtime 中创建普通目标并向 PM Move 原 Namespace 的测试，在旧 leaf 上以 StalePermit 失败，修改后1 PASS，重复 Close 返回 StaleHandle；日志 `/tmp/scriptos-m1-pm-namespace-close-{red,green}.log`。窄对抗性审查未发现普通 caller 授权改变或跨进程释放；sort 原13 tests通过。253重新冻结后运行原完整 producer；外部 observer 在 PM Ready 绑定真实代码，在 UART StartOrdinary 前启用公开寄存器调用/结果记录，并按实际目标开启 Identity/Credential 的恢复探针，避免与 UART 无关的热路径观察。验收条件未改，M1保持开放。

253冻结后，已在工作区补上同一 UART 失败清理所需的 Endpoint/ByteSink/ByteSource Close 分发：`uart_driver::initial_handle_specs` 的 moved extras 明确为这三项，PM原来在 Namespace 后依序关闭它们；当前 basic dispatcher也缺少这三项。各自复用原 endpoint meta / byte IO 的 Close 叶子（认证当前执行、原 handle table 和对象释放）；此改动不在253镜像中，待下一代连同最初Start失败的必要修复一起构建。

独立记录的后续配置问题：`machines/qemu-virt-m1-c3.rs::assembler_system_issuer_profile` 仍为 draft_ceiling3。`Lifecycle::commit_start` 仅结算 staged 占用，draft 在目标 finalize/D90 的 `recycle_permits_of` 才归还；默认闭包 loader+UART+Identity+Credential+Terminal 需要五个长期存活的普通目标。此项尚未改动，不用它推断当前 UART 失败，也不与本轮关闭分发修复混成一个原因。

### 2026-10-27：gen253 确认 StageHandles 声明数量错误，254 重建

253原producer57步/source_inputs_unchanged、Native13/inputs_stable、HS124016/99936均通过。NORMAL3于147.410s、SYSTEM9于2515.106s Ready；实际loader于2717.07s进入，UART Header及MemoryControl Validate于2865.495s返回 `[0,2,1,0]`。当前PM代码在Native上下文以真实64B指纹验证，base0xb96df000，ELF SHA保持前述84cc0180。首次尝试在PM Ready的Kernel页表下读Native代码不可用，外部观察已改为Kernel当前frame GP/PC定位、Native回执处校验代码，不作为产品失败。

PM公开序列给出最早业务拒绝：StageProcessSelf于2874.272s成功 `[0,2,0,0]`（ProcessSelf+Clock）；224B的StageHandles Snapshot成功，但2874.289s调用声明1个attachment，原共享codec描述符头明确word_count4/attachment_count4，Kernel返回InvalidDescriptor11。随后Permit Close0，Namespace Close0（本轮修复已获实际Guest证据）；第一个moved extra Endpoint Close返回UnsupportedOperation5。本轮没有进入Commit、UART NodeReady或登录。诊断停止后QEMU/GDB关闭，原signed raw前后SHA保持 `ea56df39ad6a7b420f3e128419c436eece6990aafa0035e1cf1ad4a2de28e4bc`；收据 `/tmp/scriptos-m1-d3-gen253-terminal.json`。

修复Native `start_stage_handles` 的固定1，改为显式附件数参数；PM从同一plan计算 `1+moved_extra_count`，loader仍为1，UART为4。沿用原CapInvokeControl构造和Kernel解析，不加codec、缓存或兼容包装。共享UART plan→描述符→Native调用的回归旧输出为1!=4（该红输出未单独落盘）；修改后1 PASS，日志 `/tmp/scriptos-m1-stage-handles-native.log`。PM ordinary_start_ 子集12项中2 PASS/10 FAIL；冻结253与当前源码单线程失败名称完全相同，首个均在Wait阶段NonCanonicalSuccess，尚未到StageNamespace：`/tmp/scriptos-m1-stage-handles-pm-{baseline-serial,serial}.log`。原fixture失败单独保留，不用它宣称新Stage路径通过。Native trap源指纹仅按固定编码改动复审更新，sort原13 tests PASS，未改计数/排序/栈缓冲上限。

下一代同时带入此前已确认的UART Endpoint/ByteSink/ByteSource清理接线，Byte close沿用原完成wait投影。另按默认五个常驻目标把签名issuer的draft_ceiling从3对齐为5；这是独立的默认图容量配置修正，不是本轮UART首个错误的解释。254冻结2213文件/46,568,566B后运行原完整producer，尚无本代Guest结果。M1继续开放。

254在root-profiles以原检查拒绝新service source：Native源码变化使包provenance变化，consumer demo的ELF/manifest也变化；其他ordinary ELF和权限/资源形状保持。原`derive-service-inputs`导出 `/tmp/scriptos-m1-d3-gen254-service-input-review`，SYSTEM仍30007B/7实例、NORMAL15323B/Environment实例0、完整catalog仍13包/1994B。逐项delta见 `/tmp/scriptos-m1-d3-gen254-service-input-delta.json`；按实际派生记录更新机器独立source/complete-selection和catalog绑定，不改原相等检查。254未completed，也无Native13/HS/Guest，其独占target已清理。

255重新冻结后原57步全部通过，source_inputs_unchanged=true；Native13 PASS/inputs_stable，HS `_start124016/trap99936`通过原容量。签名raw SHA256 `61103230288ac5eacfe9ebf6bdecddb6442452b4b6887e4a44ee411238316586`，实际PM ELF `2ce6c5b526e84304376467564cc3b5ddb57a1eb0c3982a7f2f9e2ca04680db5e`。Guest `/tmp/scriptos-m1-d3-gen255-guest`、port24857已启动，SYSTEM9在2137.927s Ready。此时尚未验证UART StageHandles/Commit和核心服务Ready。原完整接受条件未变；外部代码绑定采用Kernel frame定位及Native现场代码验证，Identity/Credential同样在实际Native返回处绑定。独占target在所有消费者退出后清理3,292,579,767B，保留output/work/proofs。

另一个独立测试夹具切片已处理此前十项baseline失败：PM测试`clock_result`仍返回[ticks,epoch,0]，而现行`BootMonotonicInstant`要求非零频率。仅把测试回执第三word对齐10_000_000，生产逻辑/断言不变，同一ordinary_start_组从2 PASS/10 FAIL变为12 PASS（`/tmp/scriptos-m1-stage-handles-pm-clock-{red,green}.log`）。直接相关的`failed_initial_tuple_keeps_unknown_extra_close_before_reply`另1 PASS。该测试区改动晚于255冻结，不以它宣称255原输入包含新fixture。M1仍开放。


### 2026-10-27：gen255 已完成 UART Commit，继续定位 Ready 退出

255后续真实公开调用显示：UART StageHandles声明4并返回累计6（2479.219s），StartCommit于2479.260s返回`[0,1,11,11]`，PM Reply成功。UART Device Map于2533.332s成功`[0,1,37036720128,4096]`；ReportNodeReady Start于2533.346s被接受，Invocation为`0x3000001000008`。2547.807s UART声明退出status6/reason0，Native GP/PC/RA指向实际UART。观察事件类型terminal表示进程退出停止，不是Terminal服务Ready。状态6也可由客户端NonCanonicalSuccess/Failure或UnknownKernelStatus映射产生，尚未捕获第一个异常回执，不能据此断言超时或ABI拒绝。原observer在退出处理前停止，runner清理QEMU；不构成D90或orderly shutdown证据。原signed raw SHA保持，private run.raw最终SHA为`7e81c5a861bc10edb10eee021ce5fb2ed3e01463ecfb4887755623d037a1fa17`，收据`/tmp/scriptos-m1-d3-gen255-terminal.json`。

同一255签名镜像以该private run.raw为输入启动诊断重放`/tmp/scriptos-m1-d3-gen255-recovery-guest`，增加UART完整Native调用/回执及Assembler实际ecall跟踪。该输入来自诊断停止，不是clean reboot/T6证据；原接受谓词保持。当前重放未到UART，继续运行。

源码另发现Ready的明确期限接线不一致：UART/Terminal/Shell沿用设备I/O窗口，Identity沿用250_000_000_000 ticks服务窗口，后者超过Namespace的100_000_000_000上限。新实现从现有Namespace DescribeGrant取得call_deadline，统一用于本次Snapshot和Start；不扩大Kernel期限，不增加重试，原取消/回收grace保持。generic Ready、UART、Credential、Terminal、Shell接入同一短helper。Credential与Shell现有窄测试返回held900/epoch1/call120并核对实际deadline120，各1 PASS；255原生产代码配当前测试的临时副本复现red（旧实现先调用Clock）：`/tmp/scriptos-m1-ready-call-deadline-red.log`。UART/Terminal无直接覆盖Ready的现有测试，未为此扩展测试实体；sort原13 tests PASS。此修改是否解释255的退出仍待完整调用跟踪，不把静态不一致当作已证实Guest原因。

256冻结2213文件/46,574,418B后启动原完整producer。M1仍开放，尚无核心服务Ready及真实登录闭环。


256在root-profiles按原独立绑定拒绝新Source，未完成Native/HS/Guest。原derive-service-inputs产出SYSTEM30007B/7实例与NORMAL15323B/Environment0，资源声明保持；完整catalog仍13包/1994B。实际delta `/tmp/scriptos-m1-d3-gen256-service-input-delta.json` 显示Ready consumer的ELF及对应manifest/provenance变化；manifest差异仅revision digest和成员长度/digest字段，未变更requirements。按实际导出更新独立摘要绑定后，257重新冻结2213文件/46,576,712B并从原producer完整入口构建，未绕过相等检查。256无存活target消费者后仅清理其独占target 1,623,011,684B，保留output/work/review/logs，收据`/tmp/scriptos-m1-d3-gen256-target-cleanup-receipt.json`。

generic Ready的Identity栈上Snapshot已只读核实：实际Identity target instance2，系统ordinary memory profiles仅为instance1/5/6；MM对无profile的Stack采用Ordinary。因此不需要为Identity另增控制页或修改内存布局。


257原完整producer57步全部通过，source_inputs_unchanged=true；独立HS仍为_start124016/trap99936。最终signed raw SHA256为`fa22c28a056fee6af9931dfbc474c80437fed04554eabd8be5edf286cb69cd6e`。外部harness `/tmp/scriptos-m1-d3-gen257-guest`以本代原始signed raw复制为私有磁盘启动port24859（不是255 recovery盘），观察点从本代实际ELF重提取；原complete谓词保持。连续收据`/tmp/scriptos-m1-d3-gen257-continuation.json`。目前仅确认启动，尚无本代核心服务Ready或登录结果。


257 Native原proof PASS13，inputs_stable=true；独占target在消费者结束后清理3,292,806,622B（`/tmp/scriptos-m1-d3-gen257-target-cleanup-receipt.json`）。首Guest于169.425s被外部observer错误停止：NORMAL失败BP地址`0x4801b17a`同时落在SYSTEM实际`commit_formal_object_wait+0x94`，当时hgatp属于SYSTEM，事件自身未能读取NORMAL失败回执。因此不是已证实的BootRootReadyFailed，不能归为产品回归。QEMU/GDB已关闭，原signed raw SHA保持。

外部observer修复明确Kernel断点的workspace绑定：从原HS `BootKernelTrapFrame` 同一frame的workspace_packed判side、hgatp_value@0x148取原地址空间标识（源有offset_of!编译断言），Kernel BP仅在对应hgatp下执行回调。Native/HS断点沿用原实际ELF/Gp位置；complete谓词不改。窄只读复核未发现显式Kernel BP遗漏或Native误套。第二Guest `/tmp/scriptos-m1-d3-gen257-second-guest` 以同代原始signed raw重新启动port24860；首轮的private盘不传入新轮。255恢复诊断仍独立运行。


为优先推进本代主链，已主动停止255的额外dirty recovery诊断。停止时未到UART，补采仅证明Source→MM调用仍在返回，不补足旧UART status6的首因。原输入盘hash保持、QEMU/GDB清理见`/tmp/scriptos-m1-d3-gen255-recovery-terminal.json`；不是clean shutdown或T6。现在仅运行257第二Guest，完整UART/Assembler调用跟踪已随同保留，后续在本代现场定位，不再额外等待旧镜像重放。


257第二Guest SYSTEM9于2140.243s全部Ready，已越过首轮地址碰撞误停现场；当前NORMAL3。原SYSTEM Assembler实际ELF为`e7dbfc86ba5bab1895ce89b830143281e498eb0d3d35565cc890283eaec8c632`，后续UART/Identity/Credential/Terminal跟踪随原接受门开启。为减少额外I/O记录，UART的补充全调用跟踪在真正NodeReady成功事件后关闭；原UART数据路径与登录验收门保持。此时尚无本代UART Ready或登录结果。


257第二Guest实际loader入口2341.001s（ELF仍`97a0177d9f4190473d28205cb50a1c4001c8d06eaec6a29db5a9dc8c512a3c86`），UART StageHandles声明4并于2501.228s返回累计6，Commit于2501.269s返回`[0,1,11,11]`，PM Reply成功。2540.962s UART声明退出status10/WouldBlock、reason0；本轮未观察到DeviceMap事件，首个失败调用尚未捕获。Native GP/PC/RA为`0x29b899c800/0x29b899e982/0x29b899d4e2`。因此尚不能用本轮确认Ready期限修复，也不能把10归因于MM mutation。`/tmp/scriptos-m1-d3-gen257-second-terminal.json`记录停止、原signed raw SHA不变及私有盘最终SHA；不是D90或正常关机。

窄代码核对没有证明Wait/Clock/Snapshot因MM mutation拒绝；Device Wait把无Ready切换目标的WouldBlock转换为resumable deschedule，普通Clock与Snapshot路径也未发现相关明确分支。MM Reserve Start的canonical WouldBlock目前会被UART直接传播，而标准MM client及RawStore已有区分未发布Start与已接受调用的处理；这些仍只是可能路径，不在缺少现场时一并扩大重试。

257第三Guest `/tmp/scriptos-m1-d3-gen257-third-guest` 以同一原始signed raw启动port24861。外部UART跟踪提前到实际Native入口：Kernel restore只定位新进程初始架构frame，Native现场同时比对本代UART entry64B与main64B，再绑定实际ELF invoke ecall，从第一条调用起记录公开words/results。保留KBP workspace绑定与原complete谓词；Ready成功后关闭补充全调用跟踪。未因此改产品代码、超时或重试上限，M1仍开放。


第三Guest外部入口绑定进一步收窄：Host实际facts中UART entry64唯一，MM在启动前已映射并Fill全部Native image页；额外main64检查没有必要，已删除，只用唯一实际entry64与原ELF ecall。新增调试停止保留同一Guest/GDB现场：错误回调暂停后等待显式inspect/resume/finish命令，成功complete仍走原出口；原接受条件不改。这是调试器行为，不改变Guest权限/重试/期限或产品状态。


第三Guest在2159.207s接受SYSTEM9，UART以真实唯一entry64绑定（本代实际UART ELF仅一个ecall，完整覆盖）。跟踪在PM首条调用时、StartCommit之前开启。UART时钟调用成功；Device Wait于2544.667s返回DeadlineExceeded8，这是原wait_for_device接受的正常分支。第二次时钟成功后，2544.757s UART向初始MM Endpoint(slot3)提交ReserveDeviceLayout(op1、request1、1页/align12/writable)；2544.766s canonical Start返回`[10,0,0,0]`。因此首个坏调用明确为MM Start准入拒绝，未发布caller Invocation；不是Device Wait或Yield拒绝。原请求绝对end为25028530170/epoch1，完整回执见`/tmp/scriptos-m1-d3-gen257-third-first-would-block.json`。暂停保留后让原客户端消费真实错误，它随即声明退出status10，再继续原退出/D90流程；没有伪造成功或Ready。

修复复用现有Native MM请求状态机：仅为其增加Device Reserve请求及Reserved结果的现有对齐/extent匹配，未顺带启用Release或其他操作。UART用该client拥有单一request序列、invocation及收尾，固定绑定原map调用绝对end和原UART_CALL_TICKS，删除原手写Start/terminal/root-attempt包装。Runtime已有的canonical StartRefused→Yield→原request重放处理接管此次准入等待；未增加重试上限、超时窗口或模式开关。MM后端本来就按requester+requestID恢复同一DeviceLayout记录，Reserved/Projecting同ID同spec不会重复分配。UART构建显式启用已有c4-memory-import依赖，Cargo required-features与模块声明同步，使不使用UART的bin保持原构建组成。

Native exact回归`device_reserve_start_wouldblock_replays_same_request_and_outer_deadline_without_snapshot`：旧生产代码begin InvalidRequest red，新代码1 PASS；固定outer900，重复Start保持原request/end，只一次成功Invocation/Take/Close，无Snapshot。真实UART consumer回归`uart_device_reserve_wouldblock_replays_through_native_memory_before_map`：冻结257 map在首个Start WouldBlock red，当前1 PASS；递增时钟下仍使用原第二次Clock+UART_CALL_TICKS和request1，之后实际DeviceMap descriptor匹配MM reservation/gva。日志`/tmp/scriptos-m1-native-device-reserve-{red,green}.log`与`/tmp/scriptos-m1-uart-device-reserve-{red,green}.log`；独占临时targets及red副本已清理。原sort13 tests PASS。现有UART wait测试的Clock0 fixture单独保留，未借此扩大测试/生产改动。下一代重新走原producer与实际Guest，当前不宣称Ready期限或此修复已获Guest通过。


258原producer已通过全部ordinary ELF/package编译，在root-profiles按旧Source绑定拒绝，未形成完整机器。UART接入既有MM Runtime后的ELF由54248B变为69712B；Credential/Terminal/VFS仅代码摘要变化、字节数保持，其余ordinary ELF不变，全部package provenance随源码指纹更新。manifest差异仅revision/member摘要和UART成员长度，requirements/权限/资源声明未变。原derive-service-inputs仍为SYSTEM30007B/7实例、NORMAL15323B/Environment0、完整13包catalog1994B；delta与审查记录`/tmp/scriptos-m1-d3-gen258-{service-input-delta,binding-review}.json`。按该实际导出更新机器独立Source/selection/catalog绑定，不改原相等检查。窄对抗性复核未发现实际UART无descriptor/guard路径的所有权或feature接线问题。

259冻结2213文件/46,595,775B并以独立target从原入口重建。曾尝试复用258 target，在任何编译前被原mkdir前置拒绝、output为空；随后使用新259 target，未修改此工具条件。258 target完成导出消费者后仅清理1,622,576,896B，收据`/tmp/scriptos-m1-d3-gen258-target-cleanup-receipt.json`。257第三Guest已恢复原UART错误退出流程，再主动诊断停止，原输入盘SHA不变；未证实D90完成，不构成正常关机，收据`/tmp/scriptos-m1-d3-gen257-third-terminal.json`。


259全部57个工件构建调用均returncode0，prepare-kernels及最终机器工件已生成；producer汇总退出1发生在最终Native分析gate，原因仅为lib.rs/Cargo.toml原sort指纹未同步。复审确认两文件分别仅UART模块c4依赖声明与required-features变化，无sort/递归/缓冲界修改，更新工作区和259分析脚本中这两项四处指纹。原producer `files()` 不含该分析py；与其原`source-content.json`逐项比较，793个实际编译输入完全一致。原失败收据保留，没有写造completed.json，没有重新编译/打包工件。

在同一259工件上重跑原`verify-formal-m1-native-stacks.py`，结果PASS13、inputs_stable=true；独立HS仍124016/99936。证据`/tmp/scriptos-m1-d3-gen259-native-recheck/receipt.json`与`/tmp/scriptos-m1-d3-gen259-artifact-recheck.json`区分原汇总失败及分析批准后的原gate通过，不把前者改成退出0。signed raw SHA为`69be7d1d8f443694b6ddf143d4f59cbecaae620b10a8bcd255cf8ff67aa4825a`。259 Guest `/tmp/scriptos-m1-d3-gen259-guest`以原始signed raw启动port24862，实际UART ELF仍唯一ecall（新offset0x3e2c）；每代观察点从本代ELF重新提取。expected Start WouldBlock只记录并交给真正Runtime继续；实际错误保留暂停现场，原complete门不变。当前尚无本代UART/核心服务Ready或真实登录证据，M1开放。

259 Guest于2785.967s接受SYSTEM9，2970.053s加载器进入实际Native，3128.091s UART的PM Commit返回`[0,1,11,11]`。UART实际entry64唯一且匹配本代ELF `4c0154c92817be522c5084fcc87df018e2c23b2d00115943d9960a02ea0513cb`。Device Wait的DeadlineExceeded仍为原允许分支；3168.870s Device Reserve(request1、原end31550576740/epoch1)再次canonical Start WouldBlock，Runtime随后真实发出Yield。该Yield尚未观察到Native返回，不能据此宣称MM Reserve/Map或Ready完成，也没有增加原10秒窗口。

3241.463s首个被外部terminal观察点捕获的声明退出是raw-store status22/reason32，但这不是根因。保留同一Guest/GDB，在当前SYSTEM hgatp和本代Kernel storage内读取原ledger的first failure：`Some(AuditCapacity)`，generation1、capacity2048、acknowledged_cut33517、attempted_sequence35566，差额2049；phase为Unhealthy11。偏移来自同一Kernel ELF的真实GOT/成员访问，Luna只读独立核对一致。证据`/tmp/scriptos-m1-d3-gen259-guest/system-generation-first-failure-metadata.json`。没有执行Kernel函数、改ledger/接受门或伪造ACK。

raw-store实际失败代码64B及两层保存返回地址已核：`finish_object_put_commit`收到Fatal，来源为`commit_new_object_put`；其保留调用帧显示第二个及后续write-set页中的Block Start helper提前出错。最后实际trap为描述符Buffer Close，Kernel返回ProcessExiting15，包装后成为NonCanonicalSuccess；剩余storage invocation预算818，因此不支持“四次重试耗尽”的解释。必要的Native代码/返回地址读取仅临时启用SUM，均在finally恢复并核对两个status寄存器；没有改变页表或恢复Guest执行。证据为同目录`raw-store-failure-return-address.json`、`raw-store-commit-failure-metadata.json`、`raw-store-retained-commit-metadata.json`和`raw-store-last-start-trap-metadata.json`。旧观察器按第六个Ready猜raw frame的比较失败原样保留；实际第六个Ready来自Entropy，Raw frame相邻，后续依实际ELF代码与当前frame核对，不把该比较失败当作产品故障。

进一步读取同一Kernel audit window的闭包事实：sealed prefix为33916/399条；2048项中2045 Delivered、3 Pending，当前closed cut35373，首批未闭合序号35374/35375/35496。故33517后的窗口并非被一个最早的Pending孔完全钉住；至少1856项已经闭合而尚未ACK。证据`system-audit-window-closure-metadata.json`，仅读取状态字节与计数，不读取audit payload。复用已保存的原只读scanner（无新构建）读取私有run.raw，当前durable anchor316、197对象、Ref tree9页/Object tree8页，Audit Head确为33517，84批已持久；最近三批共1197条全部transport/provider Success，其中1045条Raw→Block、73条Assembler、49条Package、30条Audit直接调用。日志`/tmp/scriptos-m1-d3-gen259-audit-progress.log`。这是实际窗口压力与已落盘内容，不足以把全部Raw→Block归因于Audit或证明稳态净退款。下一步只沿该实际压力点修必要主链；不扩大容量、不豁免审计，不把raw-store连带退出当成其写入规则错误。Guest仍在诊断暂停，未正常关机；M1继续开放。


259诊断现已结束：runner记录`gdb_rc=0`、interaction_complete=false、阶段await_ready_prompt；QEMU/GDB均已退出。原signed raw前后SHA相同，私有run.raw另行保留。该退出是诊断收尾，不是OS正常关机或M1验收，见`/tmp/scriptos-m1-d3-gen259-guest/{runner-result,cleanup-result,disk-result}.json`。

260修复切片复用现有Block多block请求和RawStore两个owner buffer：DMA为既有Kernel最大16页，其中1页queue/control、15页bounce；Raw读写各15页，最大单次61440B。对象payload按连续物理页批读后仍逐页验证摘要及完整对象hash；write-set仅合并连续offset，transaction、两次Flush及inactive anchor顺序未改。原Audit2048容量、Raw预算、四次重试与deadline均不变。没有新增cache、pressure controller或审计豁免。

Host RawStore四项定向测试通过（包含稀疏write-set/partial tail、所有支持logical block size及namespace末端）；shared两项原profile测试通过。实际RV64 RawStore/Block诊断构建通过，暂用259生成的Raw profile数据，只证明编译与ELF布局，不作为260generation验收。原第一次Native链接因旧exact4KiB断言失败，失败日志保留；Raw linker同步现有15页buffer。Block/RNG共用driver linker，移除重复的exact8KiB断言，由原producer按各root的DMA profile验证exact segment、marker和权限，避免破坏仍为2页的RNG。原sort分析只批准system_boot transfer常量与原测试literal变化，Audit prefix/sort/2048界限未改。Luna只读核对重渲染无副作用、payload连续及空payload、写后失败路径，无确定性问题。收据/日志在`/tmp/scriptos-m1-gen260-io-native`和`/tmp/scriptos-m1-gen260-*.log`；两个独立诊断target已清理，保留ELF和日志。正在从原producer重建实际签名工件，尚无新Guest通过证据。


260原producer现已完整exit0：57个调用全通过、13个Native Stack/SP通过，source_inputs_unchanged=true。独立ordinary Source/catalog核对原样通过，未更新批准值；prepare-kernels也接受实际DMA/bulk布局及原resource limits。signed raw SHA256 `0a4557e0cfee6d46efc8adc888ffa542bec8fb1678ea6993dbebe49da75bc526`。原RNG ELF逐字节未变，Block/Raw ELF与独立诊断产物匹配；不存在为共享linker另加RNG分支的改动。正式target已在无活动引用后清理3,292,543,199B，完整output及proof保留。

260 Guest以此原signed raw的独立副本在port24863启动，路径`/tmp/scriptos-m1-d3-gen260-guest`。所有Native/Kernel观察地址从本代ELF重新提取。沿用原complete谓词，增加真实coreutils交互覆盖；旧all-MemoryControl逐调用观察关闭，Assembler原诊断在40个结果后停止，实际UART/Ready/登录门不变。SYSTEM与NORMAL内核已进入，尚未有本代root Ready、UART Map或登录结果；M1仍未完成。


260 Guest在176.278s首次ReadyFailed，SYSTEM5/NORMAL3；actual RawStore ecall/gp对应本代ELF。status7、digest `d3d90604124752961d02232183224a0b1f57dc0912ac3c5fb5d3c870695b899d`精确匹配ReadBuffer stage3。Kernel的private_bulk_mapping_matches_class及derive_transferred_system_secret_provider_mapping仍重复固定单页，故15页窗口被拒，尚未进入原Audit耗尽点。原场景保留后完成诊断收尾，原signed raw不变，未声称正常关机。证据`/tmp/scriptos-m1-d3-gen260-guest/raw-read-buffer-first-failure.json`及原first-failure/cleanup/disk-result。

261只同步这条现有路径：composite按已认证profile的page_count核对精确长度；mechanical secret helper删除重复单页限制，继续派生owner_mapping的实际长度。Credential/Raw/Entropy三个生产caller都先经过原exact profile选择，Raw依然验证Block身份和route；页级发布/归还仍由原16页array承接，无新容量/特例/控制器。原Raw测试改为真实15页后先红(OperationDenied)再绿；原mechanical helper测试验证多页派生，普通secret路径仍拒绝。日志`/tmp/scriptos-m1-gen261-secret-window-{red,green}.log`与`/tmp/scriptos-m1-gen261-secret-helper-green.log`。Luna只读审查确认Raw的FullyMapped路径后续无单页限制，AnonymousReserved的单页特例不进入此路径。261冻结2213文件/46,610,533B后从原入口构建；M1尚未完成。


261原producer完整57步、Native13均通过，inputs_stable；signed raw SHA `720f441d9c1606a338149d80e1c45dcec0b8f68c063bc1d50329cffceaf07b05`。Guest于172.566s在RawStore ReadyFailed，digest `e262a7ed06b6b8da1fd526b1354cf2516eca40de8c51690e2600bf85cf31f256`精确匹配AnchorRead stage6/status7，已走过原ReadBuffer及WriteBuffer获取。保留现场限定读取当前Raw实际invoke64及最后112B public result，代码一致、SUM状态已恢复；最后48B envelope仍为成功Namespace observation（129024 blocks/512），没有记录精确Kernel拒绝分支PC。`fault::exact_transferred_system_secret_bulk_binding`有确定的15页拒绝条件：length/owner/provider都固定PAGE_SIZE，且每页GVA都固定mapping base。该条件用于publication及terminal；新15页逐页Host回归确实先红OperationDenied。现场证据在`/tmp/scriptos-m1-d3-gen261-guest/{raw-anchor-read-first-failure,raw-last-public-result}.json`；已诊断收尾，非正常关机/验收。

262仅把该原predicate改为整段binding长度等于owner/provider实际长度，并复用两条调用随后共同的bulk_resident_attachments作逐页GVA对齐/范围/object_page_index核对，删去重复base-only参数与判定。旧mode/binding拒绝测试保留，旧“多页本身禁止”的断言移除；同一个Raw buffer的15页逐页publication+RestoreOwner均通过，共2PASS。AnonymousReserved仍受原Buffer构造器单页约束。Luna只读复核了constructor的offset+length界、FullWindow隐含offset0、两个逐页调用的claims/attachment相等条件，未扩大anonymous准入。日志`/tmp/scriptos-m1-gen262-secret-pages-{red,green}.log`。262冻结2213文件/46,613,026B，从原producer构建中；M1仍未完成。


262正式producer再次57步及Native13通过，inputs_stable，signed raw SHA `b094acebd6a6ea493ae087847a4a32e3bf89c6e73f23a8cc3e4c3d36105530cd`。Guest SYSTEM6/NORMAL3后，于386.081s首次观察到NORMAL Audit声明退出status22/reason7。不是由这个reason号推断根因：按本代实际Audit ELF invoke64/fail48、两个编译Native frame的精确SP位移读取4个标量，saved caller RVA0x2906、probe_refusals=2048、RawCallError tag4/KernelStatus10（StartRefused WouldBlock），SUM均恢复。对应实际代码0xcdc..0xce8计数后比较0x800并跳fail7，故本次确为readiness拒绝计数墙，不能混称259的Kernel AuditCapacity耗尽。证据`/tmp/scriptos-m1-d3-gen262-guest/normal-audit-probe-refusal-metadata.json`。

263删除PROBE_READY_REFUSAL_LIMIT及其计数状态；原canonical、无Invocation的StartRefused继续经既有收集/等待路径等待provider生命周期，不新增重试、deadline或容量。原prefix/sort、2048-record spool/window、399-record batch不变；只据此更新原Audit source fingerprint为`e1b3039b911a7be749145c94ee25d3f5ae02ab492c20c853213fa2a9d26c44d2`，没有移除原sort证明门。这个简单状态删除不另造Host镜像测试，直接从冻结263原producer重建并验证Guest。262已诊断收尾而非正常关机；263编译中，M1未完成。


263原producer完整57步、Native13通过，source_inputs_unchanged=true；signed raw SHA `dcdc179688a5696f64ae864100bf740083b43134bd798dd3fb783424eaf897eb`，独立Source/catalog原绑定通过。正式target清理3,292,437,259B，output保留，收据`/tmp/scriptos-m1-d3-gen263-target-cleanup-receipt.json`。实际Guest `/tmp/scriptos-m1-d3-gen263-guest` 在496.250s接受RawStore Ready（SYSTEM7），1016.773s接受Package Ready（SYSTEM8）；因此已越过262的386.081s人工refusal-count退出。511.907/511.911s按本代Kernel GOT/storage和真实hgatp各作一次元数据读取，SYSTEM/NORMAL均phase10/first_failure None(tag2)，两个观察点随后自行关闭。它只证明该时刻健康，不能证明后续audit稳态、UART或登录。原ready/交互complete门未改，M1仍开放。


263 Guest继续运行期间，沿同一Native主链接通既有双成员corpus的用户入口：collect_user_action从原完整Catalog解析实际EntryContract，除已有shell/file/env九槽模板外，复用原ProcessSelf/Namespace两槽分支；普通核心应用只获Namespace READ。MM共享的原完整target checker同步接受该相同两槽形态；未新增启动器、工具名单或Runtime模式。USER_LOOKUP沿原catalog查找，仍排除需由admission提供LaunchEnvironment的初始shell/controller；两槽目录内容在真实User LA下运行不会取得SYSTEM subject或SYSTEM grants。USER_LAUNCH在原已知MM/PM终态后统一关闭四个仍本地Move generation，已转移者沿原StaleHandle处理；未知/未完成调用仍保留原continuation。consumer不使用argv0文本，删除固定native-content比较，保留EntryContract/单argv/NoEnvironment检查，继续读取/app、/deps并调用真实versioned answer。

新增定向Host检查用实际双成员graph验证User scope、两条Source、仅核心句柄和错误workspace拒绝。仓库旧Native fixture在进入该路径前即Manifest拒绝，未据此算因果red；只在独立诊断副本替换为263 producer真实语料（32文件，checkout fixtures未动），并令该测试policy的handle_entries覆盖既有普通应用16句柄上限。旧263 collector对最终同一测试Body失败，新collector 1 PASS，日志`/tmp/scriptos-m1-native-core-action-final-{red,green}.log`；fixture替换收据`/tmp/scriptos-m1-native-core-action-fixture-receipt.json`。Luna只读复核Move custody和未知结果保留；没有引入按SYSTEM包名判执行身份的额外授权表。原sort只更新两个文件指纹，choices仍最多9、四句柄关闭循环固定，原sort算法/上界不变。此处尚无新Native producer/Guest通过；当前263已启动机器仍使用原冻结源码，不包含本片，M1开放。


263 Guest在2812.107s被外部诊断器提前终止：补充脚本把按side索引的`_ledger_probe_bps`字典当作BP列表迭代，对str设置enabled触发Python异常，原observe.gdb的live_sample异常分支随后break并退出GDB，runner清理QEMU。此为代理调试错误，不是Guest/Kernel失败；该次未产生新ledger快照，511s的两侧Active记录仍是其原时间点，不能外推。原signed raw前后SHA均为`dcdc179688a5696f64ae864100bf740083b43134bd798dd3fb783424eaf897eb`，私有盘另存；runner interaction_complete=false/await_ready_prompt，未到SYSTEM9/UART/登录，不能验收。原事件/probe_error/stopped_snapshot和cleanup/disk-result全部保留，不重写失败。下一轮只保留实际主链必要观察点，外部补充live probe异常记录后继续同一Guest，避免诊断脚本错误再次触发机器清理。


264原producer在root-profiles独立Source相等检查拒绝，未形成机器工件。按原derive-service-inputs导出逐项比较263/264的ordinary输入，除全部package provenance随源码绑定更新外，仅consumer/program/app从35984B变为35360B；consumer manifest仍1656B，只在成员byte_length(440..442)和hash(448..480)改变，EntryContract、requirement、服务、状态、权限和资源字节不变。独立SYSTEM source仍30007B/7实例，实际ID `9d9abd767ffb8802f0945af7624bf074f362082fc0128d8519b6a547fa689900`、complete ID `8ecfd6ca122a200a8a90a6efbeac42828362d7f206892dcc9991966af90d0f50`；NORMAL source/complete ID逐字节未变。对照记录`/tmp/scriptos-m1-d3-gen264-{service-input-delta,binding-review}.json`，据此更新原machine独立绑定及catalog，未改检查。264 target清理1,622,596,597B，原拒绝和实际导出保留。265冻结2213文件/46,621,846B，从全新output/target重新执行原producer，当前root-profiles已通过。

265外部Guest观察器仅修正补充live-sample脚本异常的退出行为：记录probe_error后继续同一Guest，真正BP失败仍保留诊断暂停；未改产品或原Ready/登录/coreutils/pipeline接受条件。交互在原命令集前追加app，由本代实际ELF唯一入口64B、真实Native frame和对应exit ecall/gp绑定后记录status1/reason0，才能通过该额外项；任意其他非零退出仍走原诊断流程。不以Host投影代替/app、/deps及真实relocation执行。当前尚未启动265 Guest或取得该实际执行证据，M1开放。


265原producer完整57调用及Native13通过、source_inputs_unchanged=true，signed raw SHA `3c90837b5c38c0f4bd55a920f26f1bf163b036604219b788d7944e6caf05d506`。实际Guest `/tmp/scriptos-m1-d3-gen265-guest` 在port24868启动；本轮不再插入进度live probe。NORMAL前三根在137.182/148.090/150.396s Ready，SYSTEM6在199.677s、RawStore SYSTEM7在441.641s Ready；尚无Package/Assembler/UART/登录/app结果。正式target已清理3,292,469,912B，所有实际output/证明/host tools保留，收据`/tmp/scriptos-m1-d3-gen265-target-cleanup-receipt.json`。

等待265同一Guest主链期间，准备M1已有的第二provider版本实际接线，仅改原producer/catalog：stage已经由原corpus构建的provider2，14个唯一package输入通过15个graph node表达两个consumer direct binding，新增app-v2 Action；重复consumer节点共享同PackageRevision/ELF，不建立第二份包。ServiceInputs的catalog_order按实际forest node数映射并复用原Package发布器，完整覆盖由现有order推导，不另记covered位图；原BTreeMap对象/ref写器本已允许同revision同record，未新增去重/缓存。SYSTEM仍取原最初8包并生成原7实例，NORMAL仍8/9两个包，默认启动实例和资源不增加。Luna确定性查证/接线后父代理复核。此为准备中的未验收改动；不增加镜像Host测试，随后由原producer、实际两个版本调用证明。M1继续开放。


266原producer在独立catalog批准检查拒绝，SYSTEM/NORMAL source批准已先通过。原derive-service-inputs实际导出catalog2152B、15节点/20 actions，app与app-v2的consumer revision同为`ac2c7da5ed14ca162103e6a8e5eb918f97da54e6e79923528aaa3769339d4cd7`，分别经slot9绑定canonical节点13/14；两个provider是同PackageId的1.0.0/1.0.1。SYSTEM source/complete ID与265逐字节相同，NORMAL亦同；已有13包除provenance绑定随源码变化外，manifest/ELF/contract都不变，仅新增唯一包provider2。实际导出审阅`/tmp/scriptos-m1-d3-gen266-binding-review.json`。据此更新原独立catalog绑定，不改原检查；266 target清理1,622,274,374B。267冻结2213文件/46,625,988B从原入口新output/target构建，当前root-profiles及seed-initial-blueprint通过，证明原发布器允许同revision同record的两个graph节点并保持原默认Source。尚无两个版本的Guest调用证据。

265同一Guest已于935.853s接受Package Ready（SYSTEM8），当前NORMAL3；原实际主链继续运行，没有新增进度探针，也未把准备中的267工件替换进去。267外部脚本另备app、app-v2、app的1/2/1退出验证，检查实际同一consumer ELF入口和每次退出现场，以免将catalog/Host图投影误记为两个版本真实执行；尚未启动267 Guest，M1开放。


267原producer完整57调用、Native13通过，source_inputs_unchanged/inputs_stable均true，signed raw SHA `9ac6dfe67960ce2273836bca0c469bee9c20295cd57c610c2f56a13a5ab43c70`。actual output与证明保留，target清理3,292,147,850B，收据`/tmp/scriptos-m1-d3-gen267-target-cleanup-receipt.json`。独立265 Guest仍在主链运行观察中，尚未观察到新失败，未因267工件准备完成而替换/停止它；267只从其实际ELF完成prepare-facts/prepare-only，未启动第二台Guest，不以该构建声称版本调用通过。


M1 VFS3后续最小consumer准备：同一file-actions ELF新增ln -s TARGET LINK，直接调用现有VfsClient::create(InodeKind::Symlink)，目标文本原样传递，不加协议/客户端/路径归一化；仅LINK参数决定要取得哪个现有Directory capability，沿原已知终态关闭目录与返回ref。原VFS已经实现并测试受ResolutionRoot约束的相对/绝对链接及循环预算，本片不另造镜像Host测试，待真实ln/cat/rm/源文件保留交互。catalog添加ln别名仍指同file-actions节点，不增默认启动实例。原sort只更新file_actions.rs指纹，固定命令分支/原9槽合同不改sort或递归上界；268新冻结2213文件/46,628,618B进入原producer，尚未验收。

只读查证另登记到原M1 E4容量视图后续接线：RawStore生产实现已有DescribeCapacity(当前domain的authenticated claim logical charge)及DescribePhysicalHeadroom(anchor剩余可分配字节)；Native VFS目前只有文件/目录12个操作，未调用这两项，不能把RawStore getter算成system/others/own用户视图。此缺口不混入本片ln/Native多版本，不凭空造汇总值或完成标签。POWER/workspace snapshot-fork仍按原H/I开放项处理。


268原producer在独立SYSTEM source检查拒绝。实际ordinary导出中，file-actions ELF从91096B到91432B、其余service ELF长度不变但随共享源码指纹变化；manifest差异均限packageId、成员hash及file-actions成员length，entry/requirements/权限/资源字节未变，provider1/2与consumer ELF不变。原derive得到SYSTEM source30007B、ID `ec16323a3128a91f2b6abe155977bb0c2163bafae169045a08db444f7618a9ee`、complete `a9060fce6bf15f983a886754f4245dd8d5c0f65e9b64d081c5f2401f5a713959`；NORMAL15323B、ID `cde72590c8edd704c64e94f9df35e63db3cc84d993b050c78229287597a867e9`、complete `41288629ed35f4ccd7181e248e521172b3d367cc53cd612c50521b98eb782260`，实例/资源声明保持。实际差异与审阅`/tmp/scriptos-m1-d3-gen268-{service-input-delta,binding-review}.json`；按原导出更新独立批准，未改检查。268 target清理1,622,308,085B。

269冻结2213文件/46,629,915B，原producer57调用及Native13全通过、inputs_stable/source_inputs_unchanged=true。signed raw SHA `df8783f9c65ae645397af368d1ade0d7002ed9b7d0aea7a2481a58678dd83cf8`；target清理3,292,247,386B，完整output/ELF/证明保留。外部269脚本从实际本代ELF prepare-only完成，准备登录/coreutils/pipeline、1/2/1 direct binding调用，以及以绝对LINK路径创建相对source链接、cat、unlink后source保留；尚未启动269 Guest，不记为实际功能验收。

265实际Guest在3550.712s接受SYSTEM9全部Ready，在3865.675s进入实际loader（本代ELF `97a0177d9f4190473d28205cb50a1c4001c8d06eaec6a29db5a9dc8c512a3c86`唯一入口64B匹配），3872.293s原观察器进入第一个UART节点MM启动跟踪，4111.772s MM OrdinaryBegin Start成功；尚未到UART Commit/Ready。长等待时补收公开调用窗口于3773.736s启用，复用原Source trace BP，仅外部callback；此时SYSTEM9实际上已被接受，原callback据此自动关闭Source trace，无新Source token、无Guest/接受门改动。保留该无效诊断记录，不把它算进运行进展或Kernel健康证明。M1继续开放。


265 Guest在4283.904s于实际UART声明退出status8/reason0保留暂停；不是凭status推断。当前SYSTEM Kernel GOT/storage匹配本代ELF SHA `06495884d9030f91757acdfacb02784bb1ba43e937e6a1e2831e1f54497f9ff1`，phase10/first_failure None(tag2)，未重现259 AuditCapacity。Luna独立按实际指令复核ledger偏移，元数据`uart-deadline-kernel-metadata.json`。UART Native GP/PC/RA匹配本代ELF，invoke帧0x40和main prologue由实际指令确定；限定读取当前MM client标量，+a8请求tag4 Reserve、invocation0、start_may_have_effect0、high_water1、phaseClock0；outer ticks41656229400/epoch1，最后Clock Success ticks42728828140/epoch1，实际RVA19fe比较并在2730走本地Deadline路径。前次诊断字段3/Yield8并非本次terminal step（末次错误写已优化掉）；并未把它单独当作故障阶段。已比对Native main64，临时SUM后两个status均恢复。证据`/tmp/scriptos-m1-d3-gen265-guest/uart-mm-{poll-deadline,pending-request}-metadata.json`。故此是尚无MM Invocation/效果时，UART额外固定outer10s被调度等待耗尽；不能说MM服务执行超时、DeviceMap或ReportReady失败。

最小修复继续复用Native AnonymousMemory既有per-attempt/reap与grant生命周期：删除UART自行加在整段Reserve依赖等待上的outer deadline，DeviceMap在实际Reserved后才取得原10s调用窗口。不引入Namespace额外查询、重试上限、timeout常量或新状态。原请求ID仍1，已接受Invocation仍由原client唯一收尾。既有UART consumer定向回归把Yield推进2*UART_CALL_TICKS，旧生产代码实际返回Kernel DeadlineExceeded red，新代码1 PASS；断言两个Start均原request1，各自attempt窗口仍UART_CALL_TICKS，仅一次成功/Take/Invocation Close/Map，映射snapshot窗口在Reserved后新取。日志`/tmp/scriptos-m1-uart-init-window-{red,green}.log`，独占target清理收据`/tmp/scriptos-m1-uart-init-window-cleanup.json`。尚无该修复的Native/Guest通过证据，265仍暂停，M1开放。


265已在故障取证完成后关闭原runner/QEMU/GDB，非clean shutdown，不计M1验收。原signed raw保持不变；private run.raw最终SHA `bfbe67c10081018b25e499fff2b5968b222df6a22ba67c8bf2ae81773954c1e2`，实际进程和磁盘结果保留于原Guest目录。

270使用原producer已有`--stop-after-ordinary`阶段，14个fresh signed ordinary packages通过，未执行完整机器门。原derive-service-inputs审阅确认14包名单相同、13个manifest逐字节不变，唯一UART packageId/member hash变化，ELF仍69712B，权限/资源/contract不变；审阅`/tmp/scriptos-m1-d3-gen270-binding-review.json`。实际SYSTEM source仍30007B，ID `518c0c7c222c3586ee8ec5a74a68cd85bf6406adbcf3738eba75ab834ca6ef8b`、complete `f8b233ce069d3755704928671057ab607de5c662d20b7c5a5fe1a6b85b1c4a47`；NORMAL source/complete与269相同。据此更新原独立machine批准及catalog，不放宽producer。271冻结2213文件/46634274B，从全新output/target执行原完整producer，尚无完整门或本代Guest结果。

270 target在构建退出后清理1,622,279,715B，收据`/tmp/scriptos-m1-d3-gen270-target-cleanup-receipt.json`，保留ordinary output/derive。271外部交互脚本启动前修正followup tuple由三字段错误解包为实际四字段；抽取原validator执行help与symlink移除正反控制，未生成Guest执行证明。actual UART第一Native入口观察改由首个core NodeStart触发，不依赖旧PM trace完成事件；补充probe异常仍记录并恢复同一Guest，真正BP故障继续保留现场。

271原完整producer exit0、57调用、Native PASS13、source_inputs_unchanged/inputs_stable均true；signed raw SHA `dd3ac9c0c2ac23dc2f61dd36975b5dc2fec5321a92378f8847465be333e0ac94`。原output `/tmp/scriptos-m1-d3-gen271-output`保留，target清理3,292,190,767B，收据`/tmp/scriptos-m1-d3-gen271-target-cleanup-receipt.json`。从实际本代ELF完成facts/prepare后，Guest在port24874启动，runner/QEMU/GDB为60378/60402/60404。当前仅实际SYSTEM placement，尚无本代UART/登录/版本执行结果；不将完整离线门换算为M1完成。

271真实Guest在NORMAL前三根Ready、SYSTEM6 Ready（187.549s）后，于408.640s进入RawStore ReadyFailed，status10/WouldBlock，尚未到UART。实际Raw Native GP `0x82582800`、ecall `0x8259b278`与本代ELF对应；invoke帧0x40、fail_before_ready帧0x90/保存RA+0x88来自本代反汇编。限定元数据读取Native SP `0x8290ef40`，失败caller RA `0x8258a16a`对应write_owner_buffer_page最后的fail调用返回边界，原caller s0=25对应WriteSetWrite。先前元数据字段failure_saved_status实际为callee-saved s0，已独立更正，不作为status读取。计算digest与信封digest同为`1dc915ce55e48e4347bbcceee818a24b7ec0da13fb78f944c052c463d620f1d0`；本机小工具的stage/status摘要复算未匹配，未据此补造结论。两次SUM临时读取均恢复原sstatus/vsstatus。实际元数据`/tmp/scriptos-m1-d3-gen271-guest/raw-ready-failed-{caller,digest}-metadata.json`。

原bootstrap Read已保留RawStoreBlockCallError::StartRefused(WouldBlock)并交回retry_root_request；Write和Flush却先kernel_error扁平化，明确的未Start拒绝也直接ReadyFailed。只在原Write/Flush闭包补同一既有分支：已知StartRefused/WouldBlock返回None，仍原四次尝试和yield，已接受调用错误、descriptor/invocation收尾、write-set→transaction→两Flush→inactive anchor顺序均保持；不增加重试层/预算/超时。这是当前确定代码缺口修复；未将271已扁平化的错误强行证明成该typed变体，新Guest结果仍须验证。272冻结2213文件/46636753B，启动原完整producer。

271取证后诊断关闭，非clean shutdown。runner/GDB exit0但interaction_complete=false，source raw前后SHA相同；private raw最终SHA `d838e4ee9a0e3779cc976288c683e324ab809966871331bf0dc1ee32e6db8ade`。原失败、磁盘与进程结果保留，不算M1通过。

摘要复核更正：先前Luna复用已编译小工具并替换硬编码输入的办法没有正确改变实际hash计算，其no match不是产品事实。父代理复用272当前host deps既有blake3 rlib，以同工具链rustc直接编译独立stage25/status10小程序（未创建Cargo target），输出精确匹配上述Guest digest。源码/工具`/tmp/scriptos-m1-gen272-failure-digest{.rs,}`保留。因此WriteSetWrite25/WouldBlock10现在同时由公开failure digest与实际Native caller指令确认。

272原完整producer57调用及Native13通过，source_inputs_unchanged/inputs_stable=true，signed raw SHA `04be4b14e0d19024fc4895cf8a8f6da17b2cfb5857195bd2e0a6af4f834f3f29`。ordinary source/catalog独立绑定原检查直接通过，未再更新machine批准。actual output `/tmp/scriptos-m1-d3-gen272-output`，从本代实际ELF prepare后Guest在port24876启动，当前尚无RawStore Ready/后续主链结果。

Raw bootstrap Write/Flush窄因果回归：从271冻结与当前checkout原样提取write_owner_buffer_page/flush_block/page_block_range/retry_root_request正文，只替换clock/call_block_once/yield/fail_before_ready边界，链接272既有shared/runtime-native host rlib，以同rustc编译，无Cargo target或新产品抽象。旧Write/Flush对StartRefused(WouldBlock)各真实stage25/27/status10、1attempt/0yield失败；新各2attempt/1yield/1accepted成功。四拒绝仍4attempt/3yield/0accepted后原ResourceExhausted；已接受Kernel(WouldBlock)两路径都一次失败不重试。使用固定测试clock的deadline相等只限定该替身输入，不称生产各attempt共享一个新增整体deadline。真实512B geometry返回LBA8/8blocks。源码/程序/日志`/tmp/scriptos-m1-gen272-write-flush-causal{.rs,}`与`.log`保留；这不模拟Block设备或替代实际Guest。272 target在链接和producer退出后清理3,292,190,434B，收据`/tmp/scriptos-m1-d3-gen272-target-cleanup-receipt.json`。

272同一实际Guest在448.349s接受RawStore SYSTEM7 Ready（status0、PC+4、residue全0），已越过271 WriteSetWrite失败点；随后NORMAL peer channel唤醒可见。当前尚无SYSTEM8/9或UART、登录结果，M1继续开放。

272同一Guest在1013.286s接受Package SYSTEM8 Ready；1019.310s实际SYSTEM Assembler Native placement完成本代ELF code匹配。尚未到SYSTEM9/UART，未新增进度live probe。

等待原主链期间补M1退出码consumer：shell_action把每stage的completed bool替换为同一完成事实的Option<u64> status，取真实CompletionRecord.termination.status，pipeline排空/清理后返回末级status；不另记完成bool或第二份CompletionRecord。原Unknown key/Move custody/stop/pump/close保持。Shell保存上一命令标量，以本地20B十进制scratch给同一parser lookup提供`?`，不引入allocator；普通变量名规则不变，单引号保留、双引号及未加引号展开，`$?FOO`仅消费`?`。内置成功0、已展示的命令/参数错误1；不修改凭据/env协议或provider。初次Host命令缺package-verification而编译失败，另有新代码误把record的u64写成u32已修正；首次日志保留。正确features下原Action4项、Syntax4项及ShellRuntime1项全部通过，既有pipeline fixture以实际SDK的第一级1/第二级2 CompletionRecord验末级2，并保留部分启动失败/资源耗尽返回1和原cleanup断言。Luna仅改parser小片并只读对抗复核三文件，未发现确定问题。日志`/tmp/scriptos-m1-shell-status-{host-initial,action,syntax,runtime}.log`；Host target清理1,074,449,663B，收据`/tmp/scriptos-m1-shell-status-cleanup.json`。尚无该功能的Guest证据。

273已生成freeze2213文件/46643725B，但本次ordinary-only命令实际从checkout执行，未把freeze当作该命令来源；期间未再修改源码，原producer source_inputs_unchanged=true，14个fresh signed ordinary packages通过。actual phase source_content_sha256=`48a240c49e1d30aa2327f94dc80f4b654da2204c45c8dd9e34e21c77a72dc51f`；原derive-service-inputs已导出后续独立绑定输入，尚待审阅，不称完整机器验收。future274仅准备外部scripts，额外用export EXIT_STATUS=$?→env读取真实Shell的1/2/1结果，未启动Guest。当前272保持运行，不因后续工件准备替换它。

273实际ordinary绑定审阅：14包中7包ELF/manifest身份变化（credential/env-actions/environment/file-actions/identity/shell/terminal），仅Shell ELF长度171256→171976B，其余6长度不变；版本、entry、requirements、权限/资源合同均不变，审阅`/tmp/scriptos-m1-d3-gen273-binding-review.json`。实际SYSTEM source30007B/complete ID分别`ec9f8794882a6005ad02e4fab9e29a0c12874ed3a5f73a3d804c28ea3f94c66f` / `0fb44ee81b79543553bcc23045136c5ffac0089c33731a8b41ac67312cdc54b3`；NORMAL15323B分别`936e61da29921259050c73812551138099ec8cf2d8748debf1945e9dd2898bc1` / `a36cf3cd80938ebdb5e03d96a5164cdb1f5621b0193126d5922d6bb63f8e49a0`，原实例/owner limits保持，catalog2226B。按原导出更新独立批准，不改检查；273 target清理1,622,400,025B，标准收据保留。

272同一Guest在1105.804s实际SYSTEM Assembler ReadyFailed status22/WrongState。公开failure digest `9f09de2a20b14faab5a75b28ebd80f91ed075342472ba1c68cc4eca4e1cbaa06`由通用裸BLAKE3 stdin工具复核为Stage8/Persist、无detail。工具`/tmp/scriptos-m1-blake3-stdin-bin`及源码保留，专属Cargo target已清理。实际本代Asm ELF fail_with_detail帧0x8c0/保存RA+0x8b8；只读当前Native SP `0x8e9bceb0` 的caller RA `0xa06a15b8`、detail flag0及two words0，记录`assembler-failure-caller-metadata.json`。实际原caller指令addi error_ptr,sp,0x20d0，限定读取该参数16B得到[12,0,4,10]，按本代fail_prepare指令落Persist非Kernel错误status22路径，与Source(StartRefused(WouldBlock))分类相符；不是凭通用Rust layout偏移猜错误。记录`assembler-persist-error-tag-metadata.json`，临时SUM均恢复，未读凭据/用户数据。

原Recover/BootSource已使用既有same-end admission wait，但persist_with仍直调raw_call。原persist_absent_head测试仅增加一次明确Start拒绝，旧代码真实red Source(StartRefused(WouldBlock))；最小改动将Persist闭包复用现有call_with_admission_wait，每次原请求仍用原绝对end/idle参数，只有已无Invocation且descriptor关闭成功的StartRefused/WouldBlock重试，已接受/未知结果不进入重放。新定向1项及原persist_10项全通过，6原请求为7Start/6Take/6Invocation Close/1Sleep，Snapshot Close核同全部Snapshot；旧red未到新增计数断言。日志`/tmp/scriptos-m1-assembler-persist-admission-{red,green,regression}.log`。未增加等待层、预算、owner或协议，实际新Guest仍须验证。272已取证后诊断关闭，非受控shutdown；原raw前后对账见其disk-result，interaction_complete=false，M1开放。

274冻结2213文件/46648701B后执行原完整producer，在原root-profiles独立Source检查拒绝，未形成完整机器通过记录。原derive输入对照273，仅8包ELF哈希/packageID变化且所有ELF长度不变；所有entry/requirements/权限/资源字节保持，Source长度/owner limits/部署顺序不变，审阅`/tmp/scriptos-m1-d3-gen274-binding-review.json`。据此更新原机器独立Source/catalog批准：SYSTEM30007B，ID `4f05078930188f62eed87f81a4d6d834d2fd8f78084dc36b8e6685bd10f90fcb`、complete `cf293804c328a743205d31b14b5adc91f185f4bcf31daeb4c7be0aa34ec33d3d`；NORMAL15323B，ID `7494adefce8dd8b1589eebbaee63de8d4cbe2eaf57dee5d7fcaef5cb362b4df2`、complete `7c942ebb90e19c9cb38f48b322ecd3e21a1a6dbb8b44e178cdb7177e1ac374af`。原拒绝保留且检查不改，274 target清理1,622,322,169B。Assem Persist Host target清理1,534,783,209B，分别有标准cleanup收据。272private raw最终SHA `1e469734fbb5a811a1a088f13bc99fece0fad7d7b94cb5d72762136f685d1f2c`，原signed raw前后相同；不是clean shutdown。

275冻结2213文件/46649755B，原完整producer57调用、Native PASS13、source_inputs_unchanged/inputs_stable=true。signed raw SHA `be3a295ab8a936efd5ab44578cfdcc9cbc30ee7eb6b73d5ec4966e03b921f8b0`。原output `/tmp/scriptos-m1-d3-gen275-output`保留，target清理3,292,306,479B，收据`/tmp/scriptos-m1-d3-gen275-target-cleanup-receipt.json`。从本代实际ELF生成facts/prepare后，真实Guest在port24878启动，目录`/tmp/scriptos-m1-d3-gen275-guest`；初始SYSTEM placement可见。当前仍无本代Assembler Persist通过、SYSTEM9/UART或登录及`$?`的Guest证据，不勾M1。

275实际Guest runner/QEMU/GDB为95406/95429/95430，SYSTEM/normal kernel动态placement来自本代实际执行。NORMAL前三根及SYSTEM6(188.733s)接受Ready，RawStore SYSTEM7在418.559s接受（status0、PC+4、residue全0），当前继续Package→Assembler，尚无本代Persist完成/后续主链结果。

顺同一已确认Root Raw admission问题复核紧邻pre-Ready路径：assembler_raw中剩余直调raw_call的read_initial_blueprint_with也将明确Start拒绝作为配置读取失败；nested assembler_assembly.with_raw_bound本已有原四次/outer机制，guarded runtime读取持有parent Reply，二者未改。只将初始配置读取闭包复用原clock/window下的call_with_admission_wait，与Recover/Persist保持一致，未改全局SDK。原initial_blueprint用例追加一次Start WouldBlock，旧red/newgreen；新4Start、4Snapshot/Close、3Take/Invocation Close、1Sleep，配置/Selection字节仍精确相同。日志`/tmp/scriptos-m1-assembler-blueprint-admission-{red,green}.log`，target清理收据`/tmp/scriptos-m1-assembler-blueprint-admission-cleanup.json`。这是同类缺口的小修，尚未新Native构建，不属于当前275冻结/Guest；本轮不为它切断当前主链或立即换代。

275在921.259s接受Package SYSTEM8 Ready；926.770s实际SYSTEM Assembler Native placement匹配本代ELF `2c94a878f2599580d7a0b5d133aae18018fa6b420fbdbfa1a798c66095223643`。既有公开Package调用标记在1104.979s进入operation3，按本代prepare_inputs顺序（prepare持久化→read_boot_source→check_package_graph）确认已越过272 Persist失败点并完成所需Source读取；不等同整个Assembler Ready。Source补充跟踪在1498.218s按原200请求上限自动关闭，没有追加live probe。当前SYSTEM9/UART/登录/app仍待实际结果。

等待275主链期间，只做后续M1资源项的确定性事实准备：复用275实际RV64 SYSTEM profile include和原target，唯一编译参数增量-Zprint-type-sizes，构建成功、未跑额外Guest/测试、未改源码/配额。FORMAL_RUNTIME_STORAGE实测75,304,960B(0x47d1000)：顶层Runtime57,774,080B、Publication16,842,048B（含16MiB kernel stacks）、idle stack524,288B及其余scratch/事务/padding；合计匹配。Runtime内ResidentPageAuthority33,751,072B（20,480 slots）、BootGenerationState21,114,472B（内含BootRootMaterializer19,288,520B及resident gateway1,644,432B）；VmCore1,794,048B内嵌在StartCommitAuthority1,933,312B中，不重复相加。实际日志和布局`/tmp/scriptos-m1-rv64-storage-layout-{build.log,summary.json}`，专属target已清理并receipt。这只解释当前固定元数据成本，不据此虚构562MiB最小需求或宣称256MiB/多hart矩阵通过，不混入当前主链修复。

### gen275 启动慢的实际热点与用户页查询修复

同一 Guest SYSTEM9 在 3960.441s accepted，首个 UART node 在 4244.694s 启动。未将这些中间事实记作 M1 完成。3860.249s、3947.963s 与 4426.874s 的寄存器采样均显示 SYSTEM kernel 在 RawStore trap 内执行 BLAKE3/其 memcpy；Native GP `0xb1256800`、陷入 PC `0xb126f31c`。一次性 `Hasher::update` 入口断点在 4089.272s 取得长度 4096、caller RA `0x5228b400`（kernel base `0x520a8000`，RVA `0x1e3400`），精确对应本轮 ELF `supervisor_branch_digest` 中对页表页的哈希。没有读取用户或认证载荷。

源码链为 Buffer ReadControl → `prepare_current_user_range` → 每页 `query_user_resident` → `walk_read` → `verify_root_supervisor_branch` → `verify_live`。每次为用户页取许可都遍历/哈希同一 slot1 子树，输入量是其 L1 加全部非空 L1 项指向的 L0 页。这是已确认的重复成本；尚未取得修复后的 Guest 启动耗时，不能把它宣称为唯一瓶颈。

最小修复让只读 `walk_read` 保留 exact root entry 和原用户 PTE/owner 检查，不再全树重哈希；唯一通过 `locate_leaf` 进入的 protect mutation 仍先做原 full branch 预检。adopt、StartCommit、scheduler switch、map/unmap、D130 和 final release 的原有 live digest 门保持。没有新增缓存、epoch、owner、开关或超时。新增 uaccess 用例在旧代码返回 Corrupt（red），改动后通过，并证明 root entry 漂移仍拒绝、protect 与显式 publication gate 仍拒绝外部分支漂移。原 Supervisor 15 项与全部 VM 75 项通过，日志 `/tmp/scriptos-m1-uaccess-walk-{red,green,vm}.log`，清理回执 `/tmp/scriptos-m1-uaccess-walk-cleanup.json`。下一次真实构建/Guest 用于测量效果。

### gen276/277：第一次性能复测与下一处同 gate 去重

gen276 ordinary-only 从冻结目录构建，14包完成、source_inputs_unchanged=true。与gen275的全部manifest无差异，生成的ordinary/normal Source、selection及catalog八份工件也与已批准gen274逐字节一致；因此没有修改机器绑定。对应target清理1,622,322,160B。

gen277完整57调用、13根Native栈门PASS、source_inputs_unchanged/inputs_stable=true；原signed raw SHA256 `02fe7d87387f64957c3be4b9bbba7a34cf669bbe2cf2c2b3fe87c344534d09e6`。target清理3,292,317,127B。同一观察流程的新Guest前三NORMAL Ready为123.190/125.444/125.780s，SYSTEM6为146.612s，RawStore SYSTEM7为324.778s；gen275对应为131.010/141.540/143.595、188.733、418.559s。RawStore累计提前93.781s（22.4%），不能据此宣称整体M1完成或所有瓶颈已解决。

新Guest 231.2s的有限采样显示余下branch检查来自`preflight_asid_switch`及`locate_leaf_path`。468.174–468.183s的4次后者入口，其caller RA均为`0x59251134`（kernel base `0x5900a000`，RVA `0x247134`），精确对应`commit_prepared_unmap`内部assert重新walk；仍是RawStore Native trap。源码闭包核对PreparedPageUnmap非Copy/Clone，所有生产prepare→commit/abort均在同一exclusive gate中完成，materializer scratch也无跨syscall/重试暂存。下一处去重仅将`locate_leaf_path`改exact-entry/local-path检查，完整branch检查移回retained、unmap校验、device直接unmap和prune的原前置点；`walk_or_create`仅有`prepare_leaf_slot`一个已完成full preflight的调用者，内部也只核exact entry。没有新增缓存、状态、模式或API。此段代码在checkout准备，gen277未包含，待本轮VM回归与后续真实Guest验证。

另gen275在4685.981s以UART exit6诊断停机保留：首次ReserveDeviceLayout request1经过两次无Invocation的WouldBlock后被接受，Take返回transport/delivery成功、provider status3（StaleRequest）。此状态也可由MemoryControl StaleHandle映射产生，尚未归因于请求高水位；没有调大请求号或放行错误。gen277仅为该实际请求补充最多8次public DeviceLayout MemoryControl回执诊断，未更改验收门。

第二处prepared/local-path去重的VM75项回归通过，日志`/tmp/scriptos-m1-prepared-path-vm-green.log`。首轮扩展测试夹具漏建ASID，在真正map时触发原约束，修正为独立empty root加已绑定mapped root后全部通过；没有修改production来迁就夹具。原adopt/scheduler/D130 drift用例仍通过，新增protect/unmap drift断言也通过。对应target按`/tmp/scriptos-m1-prepared-path-cleanup.json`清理。gen278将消费此最小增量，gen277保持原运行继续。

性能复测继续：gen277 Package SYSTEM8 Ready737.421s（gen275921.259s，累计提前183.838s）；Package graph op3实际接收913.928s（原1104.979s）。6次寄存器采样1031.397–1041.412s中5次位于kernel Hasher/BLAKE3/相关memcpy，剩下一次在kernel外；此为有限热点采样，不是全量CPU占比。source trace在200条请求处1283.896s按原上限关闭。

gen278从冻结目录完整57调用、Native13门PASS、source输入稳定，signed raw SHA256 `7dbc108613eb94a7df59b8d011bf757ce88ead5d9e0dd17f49463141dd1a9b7f`。target清理3,292,333,366B，Guest于独立24881端口启动，gen277继续。更早一次gen278构建因工作目录误指checkout而立即终止，其进程树退出后output隔离为`/tmp/scriptos-m1-d3-gen278-abandoned-unfrozen-output`，target清理464,787,309B；该轮没有产物被复用或记为通过。

分开记录的架构债务，未混入本次去重：
- M1 VmCore leaf attachment ledger为20480项；每次leaf_owner/leaf_attachment查询线性扫描并验证完整数组，普通bulk按页重复。全局RP reverse closure在D130回收，不是普通bulk terminal每次做全局扫描。当前实际采样仍主要落在hash，尚无依据为此引入新索引或第二份账本。
- BootstrapPageTables当前RW权限同时用于G-stage建表和最终VS alias；生产写者只有Bare阶段commit建表，但ABI还要求source release撤VS leaf，当前formal materialize→external inventory freeze路径未找到此VS PTE写入。不能据“暂未找到写者”直接把alias改RO并删除原live门；真正只读收束须独立解决build/final映射与source closure契约。本次没有更改这些权限或放宽契约。

### 2026-10-27：收束到真实的bootstrap/VM所有权交接

用户再次指出启动过慢、质疑过度校验后，按内核实际所有权重审旧live-digest要求：slot1外部子树只由Bare阶段bootstrap创建；adopt后无合法生产写者，普通VM API拒绝该slot、VU leaf始终U=0、生命周期owner为kernel incarnation。任意内核内存破坏也可同时修改arena、seal和预期digest，因此把相同内核内存反复hash并不形成独立的安全边界。此轮取代前面两次局部去重：完整结构/摘要验证留在建表和唯一一次adopt，运行期检查root exact entry、当前本地PTE/权限、owner/generation/资源闭合；不再为query、map、ASID switch或D130重复计算external subtree digest。没有更改RW权限、Source闭合、签名校验、PTE_U/保留slot、句柄代际或实际user-range检查，也未新增缓存、epoch、模式或所有权实体。

`BootstrapSupervisorBranchSeal::verify_live`私有方法改名为`verify_for_adoption`，生产唯一caller是adopt；`verify_range`仍按实际范围走树验证权限。VM删除运行期live-hash helper，所有root入口仍比对exact entry。原“测试直接改写已adopt外部内核内存并要求每次hash发现”用例改为交接前摘要漂移拒绝，以及运行期root-entry漂移拒绝user access/map/protect/unmap、old→idle硬件边和D130 prepare/commit。全部VM75与supervisor bootstrap4通过，日志`/tmp/scriptos-m1-supervisor-ownership-{vm-green,bootstrap}.log`；首轮新增测试夹具误写free-pages常数8（实际Core32），已改为同实例初始free-pages观察，不改production。target按`/tmp/scriptos-m1-supervisor-ownership-cleanup.json`清理。D126、memory架构和startup文档已统一为最终所有权约束；原运行期每次rehash/必须先RO的要求由本节替代，保留RO硬化与Source VS closure独立债务。

gen278已观察RawStore SYSTEM7 Ready268.319s，较gen275418.559s提前150.240s（35.9%）；该Guest仍是第二次局部去重，尚未包含本次最终收束。gen279将消费最终代码做真实启动复测。

### 主链后续修复：非布局journal误推进Kernel布局槽代

对gen275 UART的provider3继续读源码时确认一项直接协议错误：MM在原runtime_layouts共享槽里存Source/Ordinary业务journal；这些操作没有Kernel layout projection，却在退休/复用时把该槽generation加一。退休后Vacant不保留requester，任意后续caller的Device/Anonymous reservation会复用这个代；Kernel同slot未见布局发布/释放，仍期望原代，于是Project的早期generation检查返回StaleHandle，再由MM映射为StaleRequest。这是可重现协议错误，是否正是gen275 UART本次分支仍待public MC回执；没有把两者提前等同。

Source对外身份是既有global virtual/residency operation，Ordinary身份是request/launch/creator/AS tuple；其私有槽generation并不是Kernel的布局发布事实。最小修复在原字段保存Kernel布局代，非布局记录的复用/退休不递增它；真正Device/Bulk/Anonymous的Kernel release/ack后递增流程保持。Source私有字段更名layout_generation澄清含义，没有新增计数器、pool或账本。

两个原用例以正确Kernel fresh代1做断言，在旧production中分别得到代2（red），修复后均green，日志`/tmp/scriptos-m1-mm-layout-generation-{source,ordinary}-red.log`及green.log。MM模块整体86pass/14fail/2ignored；在MM修复前gen279冻结目录跑同一模块，失败名称和规范化panic内容完全一致，14项全是原有Manifest、heap、footprint及poll夹具问题。没有修改这些夹具或产品校验去凑全绿。baseline.log与baseline-cleanup.json保留，独立baseline target清理1,008,934,197B；green target清理1,518,018,474B。待gen280 ordinary产物重建/绑定审阅及后续真实Guest。

gen279最终收束版完整57调用、13根Native门PASS、源码输入稳定，signed raw SHA `4bb507e7587b87d008c5d4c410a3306726fa3a582b2eb45c230ea1ac89d27bfa`；target清理3,292,247,075B。真实Guest前三NORMAL Ready120.890/123.031/123.386s，SYSTEM6 133.233s，RawStore SYSTEM7 175.019s，较初始gen275 418.559s提前243.540s（58.2%）。仍不等于M1完成。旧gen275错误轮和gen278对照轮按原runner诊断关闭，source raw均逐字节不变，private final SHA分别`3c0253c57f6bf0f805aacf3f08e144882fd742323934fa26226a75ab7c676596`、`b70b0ae93bce07cf2709d65c4adaf5683ae07b43c9b7cb6782838e21598e36d3`；这不是clean-power验收。

### 本地页归属查询不再全量验证无关记录

gen279在475.858–485.878s的6次寄存器采样里，5次落在`leaf_attachment/leaf_owner/validate_unmap_resident_4k`，无Supervisor重hash。原`leaf_attachment`在筛选location前逐项验证整个20480项kernel ledger；两个table_has_*也先验证无关记录。最小修复仅将validate移到匹配location/table之后，保留相关owner/state合法性和重复location拒绝；不加索引、缓存、counter或新集合。全root回收仍核对其全部待退役PTE/attachment。原duplicate/malformed用例补充相邻两页：损坏B的owner时A查询仍有效、B查询拒绝、全root回收在effect前拒绝。旧production下该断言red，改动后VM75全过；日志`/tmp/scriptos-m1-local-leaf-check-{red,green}.log`，target清理2,459,191,926B。

gen279实际Package SYSTEM8 Ready334.664s、Assembler SYSTEM9 Ready851.058s，对比gen275921.259/3960.441s，累计分别提前586.595s、3109.383s（SYSTEM9缩短78.5%）。first UART node start914.820s。该运行还未包含本节ledger局部验证和MM非layout代际修复。旧gen277对照轮现按原runner诊断关闭，指标保留而不计M1/clean-power通过。

gen280 ordinary-only 14包/source稳定通过，所有ordinary manifest与gen279完全一致，派生八份Source/selection/catalog文件与已批准gen274逐字节一致，没有改机器审批常量。target清理1,622,281,358B。MM三处source pin按实际增量复核更新（无sort调用、容器上限或输入界改变），原sort-bounds13测试通过；回执`/tmp/scriptos-m1-mm-layout-generation-sort-pin-review.json`。gen281完整producer将消费全部当前最小增量。
### 2026-10-27：用户明确冷启动最多10秒；驻留页去除平方级重复扫描

用户要求最小自检、秒级启动、最多10秒。后续以冷启动至真实trusted console可用的墙钟时间衡量；基础Ready、Host测试、producer通过均不能替代此目标或M1验收。此前带大量断点的诊断轮耗时保留作热点/相对比较，下一轮正式计时不附加调试器或断点，不把密集观察开销当成OS启动时间。

gen281完整57调用、Native13 PASS、source输入稳定；signed raw SHA256 `11f9c21ff9545e29f3ae946ae11e1b51ca0faef7387586ea34d4bceee7bdb95b`。诊断Guest NORMAL前三Ready112.373/113.786/113.994s，SYSTEM6 120.627s，RawStore149.168s，Package284.622s；317.843s停在dispatcher共用runtime_stop。检查CSR/frame匹配不能反推出具体分支；最初仅由共用stop地址和a0=2推断terminal scratch为ARMED是错误归因。主轮与复测轮实读该state均为0，未发现scratch写入。错误原因仍未确定，没有删除相关不变量。复测轮的只读dispatcher validation replay改变了诊断执行PC，因此其后进展不算正常验收证据。两轮按原runner诊断关闭，原signed raw均不变；各自private final SHA分别`974d88c032b44d84ba2521717565f061e19b6e61a53223904a16c4a13d8b6cf6`、`df5177569f4dce72a5eb4b15d431f7b931d81e38b64c99b8759d9dc979b449fc`，均非clean-power完成。

同一gen281复测轮在首次Ready前22–36s的8次仅寄存器/代码地址采样中，6次落在`ResidentPageAuthority<20480,16>::backing_address_is_owned`。该方法每导入一页都遍历20480个、约1648B的槽，形成平方级工作量。生产GPA并非MM/VU输入，而来自Kernel私有typed HiveBase gateway receipt；HiveBase唯一FrameLedger负责物理extent分配、租约与复用，既有receipt验证绑定原request/page/operation/workspace/lease。去掉5处typed receipt admission的全池GPA重复扫描，保留这些精确绑定；legacy host generic注册路径仍保留自身扫描。没有新增索引或第二份所有权账本。

BootRootMaterializer按canonical root/mapping/page单次推进，BootImportWindow在Building阶段以reserved_count推进；两条私有boot reserve不重复提交已成功identity，因此删除其全池identity查重。原resident authority仅新增一个可环绕的空槽搜索起点；slot状态仍是唯一分配依据，full/abort/reuse仍可见。现有fault/resident129、FrameLedger20、BootImportWindow2全部通过；新增环绕、容量耗尽和abort复用覆盖。anonymous/cache测试改为拒绝错page/operation/lease响应且保留原页与reservation。两个boot-generation回滚fixture改用wrong page generation receipt；当前在进入修改路径前因RootPlan/manifest fixture构造失败，未计为通过，未扩大本轮修复。日志`/tmp/scriptos-m1-resident-boot-scan-*.log`，host target清理2,493,097,069B。

相关最小增量已独立提交：`742ead7c`（驻留页扫描）、`4cd926a6`（先前已验证的VM ownership/local attachment检查）。其他工作区M1改动没有混入这两次提交。gen282从冻结目录构建，使用完整source revision `742ead7c0ec37308091302ccf57d3be8a69e39a4`；冻结源也含尚未提交的既有M1工作，不能将Git revision误当成clean checkout证明。当前尚无≤10秒达标或M1完成证据。


### gen282/283：冷启动 10 秒目标与 HS 热路径证据

gen282 完整 producer 为 57 calls，Native gate 13 项通过，`source_inputs_unchanged=true`；Guest 所用 raw SHA256 为 `dfb49188816e9b98aedee4b0280ad20dda0c93dbbe9cbef4865c816577602b97`。无 GDB、零断点 cold-bench 在启动后 10.012788s 记录 `ten_second_target_missed`，此前未出现 trusted console。此轮未达到冷启动 10 秒目标。记录见 `/tmp/scriptos-m1-d3-gen282-cold-bench/events.jsonl`；后续少量寄存器采样见同目录 `samples.log`，因此不再将其后的运行描述为全程无 GDB。

后续有限采样涉及 `FrameLedger::owns_boot_extent`、`boot_private_handoff::validate_closed_boot_mapping`、Kernel `validate_unmap_resident_4k` 与 BLAKE3/Hasher 热路径。采样只有少量寄存器时点，不据此声称各路径精确占比。HS 快路径改动 `94751ecb` 与相关文档 `3643f2b4` 已提交；RV64 release `cargo check` 通过。host cargo 因 `sbi-rt` 硬编码 RISC-V 寄存器而无法运行，不记为测试通过。gen283 冻结构建仍未达标。gen282 target 清理记录见 `/tmp/scriptos-m1-d3-gen282-target-cleanup.json`。本节不表示 M1 完成，也不表示 10 秒验收通过。

gen283 完整 producer 为 57 calls，Native gate 13 项通过，`source_inputs_unchanged=true`；Guest raw SHA256 为 `720e4c16379af38d2908f41debbacc41ce6bec7f1000eae1040d53ad6734a87e`。零断点、无 GDB 的前 10 秒 cold-bench 在 10.007842s 记录未到终端；之后首次公开采样见 PC `0x8024acba`，对应 `BootResidentOperationLedger<20480>::transport_slot`，当时 source 仍在 init，`vstvec=0`。因此本轮未达 10 秒目标；后续采样不属于零断点、无 GDB 测量。改动 `2281af50` 已提交，RV64 cross-check 通过。gen283 与 HS resident-scan target 清理记录分别见 `/tmp/scriptos-m1-d3-gen283-target-cleanup.json` 和 `/tmp/scriptos-m1-hs-resident-scan-target-cleanup.json`。不据此宣称 M1 完成或 10 秒验收通过。


### 2026-10-29：D140 的 Package 查询去重

Package Ready 前仍完整核验所有 winner 的内容映射、Native profile 和当前 provenance。Ready 后，同一不可变 publication 的范围请求不再重新收集、校验全部对象；只读取 winner record 和目标映射的 index/fragment，完整对象私有分配仅用于 AcquireSource。RawStore 首读认证、session/store 绑定、前后 winner Ref、外层 deadline 和 caller buffer gate 保留。没有新增缓存、receipt 实体或开关。

三个独立精确测试通过：跨 fragment/末片/完整对象读取与旧 ObjectVerifier 字节一致；缺失 index 和短 fragment 拒绝；当前 codec 构造并经完整准入的数据包可服务四类查询，Ref 漂移拒绝。RawStore R1 receipt 的五项原测试也通过。日志 `/tmp/scriptos-m1-d140-{admitted_content_ranges_match_full_verified_bytes_across_fragment_boundaries,data_only_published_record_serves_each_range_from_the_same_verified_publication,admitted_range_reports_missing_or_short_target_storage}.log` 和 `/tmp/scriptos-m1-d140-raw-store-receipts.log`。首轮完整查询测试数据不足一个 fragment，却请求跨片偏移，修正 fixture 长度后通过。

整组 package_raw 测试未通过：旧 Native manifest fixture 在进入本次路径前以 Contract 解析失败，后续 heap 测试中止；没有放宽生产解析或扩大到整套 fixture 迁移。详细记录 `/tmp/scriptos-m1-d140-package-raw-tests.log`；孤立旧 revision 测试也在 fixture 构造失败，见 `/tmp/scriptos-m1-d140-record-revision.log`。这批改动只完成 D140 的 Package 查询部分，assembler 的 eager 收集和重复校验仍待处理；尚无本轮完整 Guest 启动时间、≤10秒或 M1 完成证据。


同轮 Native 自检去重 `1a5ba8fe`：完整 `check_package_contents` 已对同一 immutable object slices 执行 `manifest.check_objects`，后续 executable 只重复比对声明，不再次 hash。公开 `NativeElfDeclarations::check_manifest` 保留原长度/哈希拒绝语义。定向旧 `native_notes::manifest_checks_exact_object_and_executable_declarations` 在进入更改路径前因旧 ELF note fixture `InvalidDeclaration` 失败，日志 `/tmp/scriptos-m1-d140-native-notes.log`。当前 core 重建 host producer 后，对 gen2026102904 新生成的 14 包执行原 `derive-service-inputs`（含完整内容/profile/provenance 检查）成功，八份派生工件与去重前逐字节一致，日志 `/tmp/scriptos-m1-d140-native-current-core.log`。

构建过程未计为 Guest 通过：gen2026102901/02 缺离线 std 依赖 foldhash0.2.0；补齐后 gen03 又缺 getopts0.2.24，随后按 nightly2026-07-20 自带 rust-src Cargo.lock 补齐缓存。gen01另有误填 source-revision 参数，未使用其产物。gen04 到 root-profiles 时拒绝 stale SYSTEM Source selection；原派生入口显示新旧 catalog 均2226B、去掉各 node revision 后完整字节一致，仅四个 node 的 revision 变化；NORMAL Source/selection、SYSTEM30007B 和 NORMAL15323B 长度、owner limits 和 instance 排列保持。`8f8f731a` 固定当前实际派生的 SYSTEM Source/selection、catalog object ID/commitment 和目录字节。没有删除审批比对或复用旧二进制。gen05 因手工误填 source-revision 立即停止且弃用；gen06 改为从 `git archive` 的元数据自动传入完整 revision，使用独立 fresh output/target。前三个失败 target 已按 `/tmp/scriptos-m1-d140-failed-target-cleanup.json` 清理。仍未取得本轮 Guest 或 ≤10秒结果。


### gen2026102907：新查询路径的完整构建与冷启动失败

gen06 在成功生成两 kernel/source 后因宿主离线缓存缺少 sbi-rt0.0.3 而在 HiveBase 编译退出；随后按整个项目 Cargo.lock 补齐缓存，未复用失败轮产物。gen07 从 `86924db89e5880fd830885d366656df864954e46` 的干净 Git archive 构建，57 calls、13根 Native Stack/SP proof PASS、source_inputs_unchanged=true；signed raw128MiB、SHA256 `571fca8c1a757f13960b379696eac8da807d3fa7287160fa64ef7cab851b4cb8`。Native helper 变更无新 sort/递归/输入计数，指纹复核13测试通过（`/tmp/scriptos-m1-d140-sort-bounds.log`）。gen06 曾在 proof 工具捕获输入前同步该非compiler-input工具并记录实际SHA，不改编译输入；gen07 的源码和工具均来自同一提交，没有此同步。

使用 `/tmp/scriptos-m1-d140-cold-bench.py`、QEMU rv64/1GiB/1hart、原 OpenSBI，在独立 run.raw 上启动；前10秒未连接 GDB、零断点，10.045134s 记录未出现 trusted console。随后只读采样属于诊断，后续耗时不记纯净冷启动数据；300.018288s 结束时仍无 console，Guest此前未退出，runner按自有PID关闭。不是M1或clean-power通过。事件/serial/寄存器日志位于 `/tmp/scriptos-m1-d140-gen2026102907-cold-bench/`，源signed raw前后未变见 `/tmp/scriptos-m1-d140-gen2026102907-source-image-stable.json`。

一次采样落在内核 BLAKE3。另两次在同一SYSTEM kernel（实际代码字节与本轮ELF匹配，base0x448ce000）落在 `ResidentPageAuthority<20480,16>::anonymous_page`，其中 caller 为 `preflight_consumed_anonymous_page`；这是有限时点，未据此推算精确占比或唯一瓶颈。后续最小改动仅合并匿名释放预检内对相同identity的重复查找：原 mutation/bulk/dma 状态条件移入已定位槽的 match，状态拒绝语义不变；commit只接收同exclusive gate内预检得到的 page，不再全表重找identity。四个生产caller均已核对在原预检/VM leaf闭合之后调用；无新状态、索引、账本或receipt。原fault匿名12项与两项secret input回收/unknown响应测试通过，日志 `/tmp/scriptos-m1-anonymous-release-{fault,secret}.log`。该修改尚未Guest复测，不声称启动加速或10秒达标。


### gen2026102908：仍未达到10秒；有限启动进度与下一处去重

匿名释放改动 `97889909` 的fault匿名12项、secret input2项通过，nightly2026-07-20/RV64 `cargo check --lib --release --features formal-m1` 通过（`/tmp/scriptos-m1-anonymous-release-rv64.log`）；首次误用stable Cargo被-Z拒绝的日志另存，不计为产品失败或通过。gen08干净源码构建57 calls、13根Native门通过，source_inputs_unchanged=true；raw SHA256 `be57fe76a7caf01a90e75441702fa9bc719d84af6638941e99a9826e62a0683a`。独立无GDB/零断点冷启动10.047036s仍无trusted console，10.202225s结束观察并按自有PID关闭；复现driver与事件在 `/tmp/scriptos-m1-d140-gen2026102908-cold-bench/`。

另启动原 `verify-formal-m1-system-qemu.py --native-namespace-mainline --timeout 300` 诊断轮，不混入纯计时。以首次kernel_placement事件为相对起点，SYSTEM PM/MM/Audit的Ready success为35.883/37.661/37.883s，RawStore为62.576s，Package为174.773s。300.302218s超时，未观察到Assembler Ready；结果FAIL/timed_out=true/inputs_stable=true，不计SYSTEM9、Namespace、M1或clean-power通过。完整收据/日志在 `/tmp/scriptos-m1-d140-gen2026102908-observer/`。没有延长超时或降低完成条件。

VM唯一leaf-slot分配入口每次从0找EMPTY，连续建表因此重复扫描已占前缀；改为单个环绕搜索hint，EMPTY仍是唯一分配依据，不增加索引或空闲计数。原容量耗尽测试补充释放后环绕、abort再复用，VM75项通过（`/tmp/scriptos-m1-vm-attachment-hint.log`）；RV64库check通过（`/tmp/scriptos-m1-vm-attachment-hint-rv64.log`）。此项尚未Guest复测，不据静态复杂度论证宣称10秒达标。


### gen2026102909：Package空页复用的实际改善与SYSTEM9之后的功能失败

Package 使用现有 NativeHeap 的本地 dealloc 保留空页复用，启动完整准入结束后才经原 MM stream 一次trim；没有新增allocator、mode、cache实体或内存额度。现有 NativeHeap Reserve/Commit/live页拒绝Decommit/Dealloc/Decommit/Release 精确用例1项通过（启用c4-memory-import后实际running1；首次漏feature跑0项不计为通过），实际RV64 Package check使用gen08原profile/flags通过。日志 `/tmp/scriptos-m1-package-heap-retain{,-rv64}.log`。

gen09源码 `0a889031`，完整57 calls/13根Native门/source_inputs_unchanged通过；raw SHA256 `29264365c92a3144d82ffe6148ce8e57896ae45f6b2ea0c5efb5ccf2d51ee424`。无GDB/零断点前10秒在10.000153s仍无console，之后只读采样属于诊断，45.011848s结束观察。一次PC0x51f04788的32B实际代码与本轮NORMAL kernel唯一匹配（base0x51c7d000/RVA0x287788，blake3::ChunkState::update），vstvec=0；第二次采样晚于自有QEMU45s关闭而连接超时，不算Guest数据。原始事件和driver位于 `/tmp/scriptos-m1-d140-gen2026102909-cold-bench/`。

为完成用户优先的M1主链观察，另用原Namespace observer持续观察（独立900s诊断上限，不更改OS deadline或10s验收）。以首次kernel placement事件为起点，PM/MM/Audit Ready success35.099/36.853/37.069s，RawStore61.341s、Package113.375s、Assembler426.480s，9根全部有Success。与gen08同类诊断相比Package Ready提前约61.4s，Raw→Package段由112.197s缩短到52.034s；两轮含断点，不冒充纯冷启动或唯一因果归因。

后续在606.981s进入SYSTEM kernel stop，整个observer结果FAIL、timed_out=false、inputs_stable=true，总elapsed609.109s；没有完成Namespace/M1/console。stop入口RVA0x190dfc，RA对应RVA0x1a61f4，实际ELF定位到formal_resumable_idle_arm_rust共用stop块。多个条件被合并，当前信息不能判定是哪一个失败，不能删某个guard猜测放行。旧RA诊断的第一个legacy SBI putchar又触发HS拒绝VS ecall（scause0xa）；这是诊断引出的第二个trap，不等同原始失败原因。完整receipt/事件在 `/tmp/scriptos-m1-d140-gen2026102909-observer/`，调用点反汇编 `/tmp/scriptos-m1-gen09-stop-caller-disassembly.txt`。后续改用标准库track_caller保留静态调用位置，observer只额外记录架构a0寄存器以便按交付ELF解析，不读取运行时Rust布局；停止条件保持。

单独记录的后续性能项（本轮未实现）：formal_entry的prepare和boot_runtime.begin_production_generation_into会分别对同一个只读Source aperture执行完整bundle/object认证。HS的seal只认证外层和kernel pair，不能宣称全部普通root对象已在HS逐对象验哈希。第一次Kernel完整对象认证仍有作用；若复用它，应传递既有AuthenticatedBootBundle到事务，Source source lease在CommitMaterialized/CommitRolledBack前只读、terminal前结束借用的合同不能被替换成仅信任摘要字段。本项不混入当前idle stop功能修复。


### gen2026102910：资源推进失败的精确调用位置

gen10 从 `ac8fe1a7` 的干净源码构建，57 calls、13根Native门与source稳定检查通过。Namespace诊断轮 `/tmp/scriptos-m1-d140-gen2026102910-observer-b/` 在509.0992s结束，FAIL/timed_out=false/inputs_stable=true；SYSTEM9全有Ready Success，Assembler相对首次kernel placement为246.542s，之后未完成Namespace或console。没有单独重跑纯冷启动，不能据此宣称10秒达标。

stop入口的标准track_caller参数按本轮交付ELF的重定位/静态Location解码为 `crates/sos-kernel/src/formal_runtime.rs:5332:23`，即 `progress_generation_resources` 返回非WouldBlock错误后的停止分支。解析记录 `/tmp/scriptos-m1-d140-gen2026102910-call-site.json`；实际a0为0x56d36e08，kernel base0x56a9a000。这次不再经legacy SBI打印，没有诊断引出的第二次HS拒绝trap。该证据排除了先前猜测的idle CSR/scratch检查分支，但尚未确定资源子步骤与错误码；不删除guard猜测放行。

已完成的gen10 Cargo target按 `/tmp/scriptos-m1-d140-gen10-target-cleanup.json` 清理，释放约3.3GB，保留交付ELF、source、raw与失败日志。下一轮仅用同一镜像的只读硬件断点读取资源报错状态及返回地址，不增产品诊断协议或重新打包产物。


同一gen10镜像的resource-probe诊断轮保留原Namespace observer全部停止条件，仅在ELF资源错误分支RVA0x196a94加只读硬件断点（WouldBlock不记录）。取得`s4=15`（ProcessExiting）、`a0=0x0000000f00000001`、`ra-base=0x196ad8`；该返回地址紧接`progress_generation_runtime_layout_reclaim`，已将错误缩小到该子步骤，不是IPC/Device步骤。随后自然进入原stop，observer FAIL；日志 `/tmp/scriptos-m1-d140-gen2026102910-resource-probe/gdb.log`，本轮工具SHA与参数 `/tmp/scriptos-m1-d140-gen2026102910-resource-probe-tool.json`。尚未定位该子步骤内部具体callee，未把ProcessExiting吞掉或改成WouldBlock。


### BootRoot退出时复用已有闲置Bulk关闭路径

两次仅保留错误出口的gen10诊断均自然进入同一stop，inputs_stable=true，分别405.089s和399.131s；未观察Ready/Namespace完整条件，明确只作诊断而非验收。第一轮最终错误出口RA-base0xa0fcc对应`exited_runtime_layout_to_reclaim`；先前若干`LAYOUT_ERROR`标签命中时s5为旧值且实际返回成功，不能据标签判断错误，只有紧接自然stop的最后记录与外层ProcessExiting证据一致。第二轮改在`frozen_generation_layout_owner`真正非Frozen分支RVA0xf954a取寄存器：实际AS slot7/generation1，原tag6（Live），预期tag7（Frozen）；父层保留s10=7对应BulkReserved，原owner AS slot8。与本轮SYSTEM角色槽一致，退出Assembler的闲置Buffer关联仍存活Package，而旧全代清理要求双端Frozen。

现有`reclaim_ordinary_owner_bulk`本来已支持退出owner保留其原页至D130、仅撤下存活provider的latent view、撤销原Buffer并ACK原reservation。去掉其仅普通进程的分类限制，改名`reclaim_exited_owner_bulk`，由原Root资源流水线在Frozen目标进入旧双冻结路径前复用。Root身份/代际/IPC与Device终态仍由原ledger和该流水线验证；没有新owner、表、cache、mode或重试分类。原ordinary caller沿用同一函数。

原普通owner测试扩为ordinary和BootRoot两种身份，均核对provider保持Live、latent view关闭、owner页留至D130、slot退休且重放无工作。新增Root分支在旧production返回StalePermit（`/tmp/scriptos-m1-boot-root-bulk-red.log`），改动后1测试含两种身份通过（green.log）；原exited_runtime_layout两测试通过（existing.log）；RV64 formal-m1库check通过（rv64.log）。首次另一个临时复现未提高Rust测试线程默认栈而stack overflow，不计产品失败；后续统一RUST_MIN_STACK=64MiB。当前修复尚未新Guest验收，不等于M1/console或10秒通过。

独立审计债务（未混入此修复）：已scrub到Released的布局，其ACK路径仍要求两端Frozen；临时沿现有consuming-secret测试追加ACK观察可得ProcessExiting（`/tmp/scriptos-m1-released-layout-red.log`）。本次实际失败是BulkReserved，因此已撤下该临时断言，后续另项处理，未修改Released准入或跳过物理关闭证明。


### gen2026102911：BootRoot Bulk修复构建通过；10秒仍未达标

`4010c0efacd390f80d722617161f80921aca1561`干净Git archive的完整producer通过57 calls及原Native门，source_inputs_unchanged=true；raw128MiB SHA256 `d825221b36760dea191914b3fd53b5321ee794ea422ff647faabf2e0d1add96d`。独立冷启动未启用GDB listener、未连接调试器、零断点，在10.037784s仍无trusted console，10.042248s按自有PID关闭；事件/实际driver在 `/tmp/scriptos-m1-d140-gen2026102911-cold-bench/` 与相邻cold-bench-driver.py。结果明确未达到10秒，未计M1或clean-power通过。

另起原Namespace observer作功能诊断。仅在它已有的ProcessExitDeclare观察hook里将Root的公开syscall wire写入gdb.log，不改变事件解码或验收条件；实际工具摘要见 `/tmp/scriptos-m1-d140-gen2026102911-observer-tool.json`。这用于区分Assembler原始退出原因与后续资源清理错误，当前观察结果待完成。


gen11功能诊断中，SYSTEM9均Ready成功，随后日志明确捕获Root11的公开ProcessExitDeclare请求 `[2,22,14,0,0,0,0,2]`，即Assembler以WrongState、Stage::Assembly主动退出。这是原始启动失败，之前ProcessExiting是后续回收闲置Bulk时的第二个失败。修复后本轮未立即命中原stop，但不据此宣称完整回收或M1成功。捕获后此incarnation已无法完成Namespace主链，按自有PID结束该诊断Guest，保留失败资料，未等待无意义的后续超时。

为继续定位原始Assembly错误，Namespace observer在已有Root ProcessExitDeclare hook处立即报告失败，复用其现有recent-public-call ring与failure context；同一公开NativeTrapFrame再记录user RA/SP。Root在Namespace完成前已退出，原完成条件已不可能满足，因此无需继续运行到统一超时；没有修改OS状态或产品校验。此工具改动不修改已交付gen11二进制。


### gen11原始失败继续缩小：Assembler取消收尾仍为Closing

在同一gen11镜像的Native错误探针c中，所有SYSTEM Ready成功。以其公开Ready ECALL在已交付Assembler ELF的RVA0x311a定位Native基址，只读硬件断点于`fail_ordinary`已加载错误判别值之后（RVA0xa742）取得a1=18，caller RA-base=0x12858。该caller前的实际ELF指令在64次Cancel结束后构造`Error::Pending`，而保留的最后state为4（Closing）；对应`assembler_ordinary.rs`末尾Cancel循环。随后统一错误映射将Pending变为WrongState/Stage::Assembly。可见退出来自未完成的取消收尾；最初使Finalize进入取消路径的原因仍未确定，不能直接扩大64上限掩盖其停滞。

本探针只读Native架构寄存器，不读Rust私有布局或更改PC；401.526s结束，inputs_stable=true，FAIL且非超时，未计Namespace/M1通过。日志 `/tmp/scriptos-m1-d140-gen2026102911-assembler-error-probe-c/gdb.log`。前一探针在Kernel页表下读取用户代码失败，是诊断工具的MemoryError，未当作OS错误；后续去掉这次多余读取。另一次较早命中Kernel stop但当时基础observer未保留寄存器，原因未定；基础与Namespace失败路径现统一保留一次寄存器（`dffc3f72`），未据该无上下文地址更改guard。

接下来同镜像只读探针在MM原有创建/控制syscall返回后捕获第一个非Success/非WouldBlock状态，以及原15-word公开Control描述符。该诊断不创建产品receipt、不吞错误、不改变请求或重试次数；目的是定位进入取消之前的创建失败，或证实第一个永久错误确实来自Cancel。


### Reserved取消误入Private lease查询的最小修复

MM普通控制探针捕获的第一个永久错误是公开15-word描述符`[4,0,3,0,0,0,0,0,0,0,0,0,0,0,0]`（Cancel/key3），Native syscall返回22。此前key3的Query仍为Reserved，且没有Begin；key1/2已有Begin和SealLayout成功，不能将其进展计为整个M1或console通过。GDB会先调用Python breakpoint callback再判断condition，因此日志中`MM_ORDINARY_NATIVE_ERROR`标签也包含1497次Success与66次WouldBlock，只有status22这一条是该条件的实际停止；不能按标签统计错误。完整384s诊断输入稳定、非超时、结果FAIL，工件 `/tmp/scriptos-m1-d140-gen2026102911-mm-ordinary-error-probe/`。

源码确认：`next_retained_ordinary_output`对无AddressSpace返回None，但随后`next_retained_ordinary_private`直接要求Created lease；Reserved请求没有任何backing lease，于是返回WrongState，使Cancel持续Closing。原`cancel_retained_building_ordinary_creator`已经能把Reserved消费为ConsumedNoCreator并幂等重放。本次只在原Query确认无AS时直接调用该逻辑，不进入物理资源查询；4行生产增量，无新状态、对象、开关或重试墙。

复用真实九根Source/Ready Host harness和原received Header/child LA，以当前gen11产物保留一个合法Reserved key，再执行取消与重放，并验证未知key拒绝、AS pool不变。旧production在实际`progress_retained_ordinary_creator_cancel`返回WrongState（red.log），修复后1测试通过（green.log）；RV64 formal-m1 check通过（rv64.log），日志均以 `/tmp/scriptos-m1-reserved-cancel-` 为前缀。Host初始化约66–68s，因此只执行此定向用例，没有扩跑整个Host场景。第三个请求最初为何在Begin前进入取消，仍需下一项定位；当前未宣称M1或10秒通过。


### 普通服务 linker 布局事实漂移修正

gen11真实签名包的ELF linker符号显示：Identity read buffer为0x29000..0x2a000，Environment raw buffer为0x1a000..0x1b000，VFS raw buffer为0x75000..0x76000；独立机器配置仍分别为0x2b000、0x1c000、0x77000。这解释了Identity在MM Begin之前拒绝布局并进入Cancel。Credential的state/raw/identity窗口与当前配置一致。本次仅更新三个实际偏移，未放宽MM布局约束。

原actual_source13测试同步到producer当前14包顺序（provider2追加末尾）、原8包SYSTEM Source和现有Credential memory profiles；catalog复用consumer形成两个完全相同publication时按完整tuple去重，不删除catalog framed node。真实Source→MM布局测试由失败转为通过（/tmp/scriptos-m1-source14-geometry-green.log，1 passed）。更新后的host producer对同批14包重新derive-service-inputs，SYSTEM和NORMAL source_object_id、完整selection ID与原独立批准值均一致，事实位于/tmp/scriptos-m1-d140-gen13-service-inputs/；无需改动批准摘要。

独立架构债务：机器bulk窗口偏移为手工批准的post-ELF事实，代码尺寸变化会使其漂移；后续应统一producer的ELF事实派生与批准步骤，本项不新增parser或固定linker ABI。

fd476b4a的gen2026102912完整producer通过57 calls、source_inputs_unchanged=true，raw SHA256 db6efc087678e2981bb44e9f137c999e1a0458c288e4b399b2fcafc55015ded7。因已知其尚无上述窗口修正，不重复运行Guest；本轮只记录构建通过，不计M1/console/10秒通过。已清理其Cargo target约3.3GB，保留output/source/log与/tmp/scriptos-m1-gen12-target-cleanup.json收据。


### 复用实际封存Source，去掉Assembler逐块重读

Kernel的objects_sealed_cache::prepare_seal要求hashed_pages覆盖所有页且完整object_hash等于原ContentBinding；Sealed observation只在真实Sealed且持有引用时返回该绑定。Assembler已有check_source_observation逐字段核对store/publication/revision/ref sequence/trust epoch/object kind/hash/length/permissions，之后又以最多480B的READ_CONTENT syscall遍历同一不可变Source。本次删除后一次遍历、两个死helper和其专用hash测试，保留绑定检查、Source custody以及MM装载/封存验证。现有绑定正反用例含16种差异和失败输出，通过1测试；未将Ready当内容证明。

gen13从18f64fb0完成57步编译，但末尾原Native Stack/SP检查因mm_registry_ordinary.rs内actual-source测试更新导致整文件指纹过期而FAIL；没有completed.json，未当作交付或Guest验收。复核该diff只有test数据/完整tuple dedup；Assembler删除的是重读，不改变现有排序调用/元素/键/数量或递归边，分别更新三个原闭包文件指纹。原sort proof 13测试通过。下一干净提交继续完整producer，不跳过原门。


### gen14实际普通包摘要更新

gen14在root-profiles前置独立批准检查拒绝：删除Assembler共享库死函数改变了普通服务的实际ELF/revision，因此旧SYSTEM/NORMAL Source及catalog固定输入已过期。未生成completed.json或运行Guest。通过该批真实14包的原derive-service-inputs命令重新检查完整Source/catalog，结果位于/tmp/scriptos-m1-d140-gen14-service-inputs/。更新机器的SYSTEM/NORMAL Source与完整selection摘要、catalog object_id/commitment及原catalog.bin，后续producer仍独立逐项比较。实际Identity/Environment/VFS linker起点仍为0x29000/0x1a000/0x75000，无新漂移。

早期formal-entry→generation认证复用尝试已撤回为独立临时补丁/tmp/scriptos-m1-authenticated-reuse.patch，未提交或计性能收益。其RV64库check通过，但原in-place合成fixture在c4-memory-import下无法完成准入，不能用此失败用例证明真实链闭合；先完成当前M1主链。该尝试未影响gen14冻结输入。


### 沿现有调用链传递bootstrap认证，去掉Kernel第二遍全量哈希

前述独立补丁已恢复并补齐有实际消费方的验证。formal entry从PreparedFormalBootstrap取其已有AuthenticatedBootBundle，沿原formal runtime→production aggregate→generation transaction传递；不再从固定窗口另建slice并重复verify_authenticated_boot_bundle。原entry/prepare仍核window上限、覆盖、对齐、完整长度与逐对象真实性，generation入口比较同一SourcePresented重建的完整authenticity receipt，继而执行原语义/布局/资源准入。事务成功提交resident receipts时清零原source借用，发生在后续Freeze之前；错误仍走原事务回滚。无新缓存、receipt、状态表或开关。

新增SYSTEM fixture定向用例验证提交页表后复用的仍是同一字节地址，并拒绝不同trust epoch的handoff（1 passed，/tmp/scriptos-m1-authenticated-reuse-binding.log）。现有真实gen15九根Source Host用例经过原begin/bind/Ready、普通Reserved取消和重放，1 passed/74.69s（actual-source.log）。使用gen15实际local profile的RV64 formal-m1 bin check通过12s（bin.log）；一次窄范围对抗性复核未发现实际链上的窗口、receipt或Freeze后读取缺陷。以上日志均以/tmp/scriptos-m1-authenticated-reuse-为前缀，尚无新镜像计时收益。

测试债务单列：旧production_boot_in_place合成fixture在改动前同样InvalidDescriptor；原NORMAL local compiler fixture也在既有check_local_roots断言前失败。未迁移这些fixture或放宽准入。本片使用真实九根Source验证正向消费，恢复原NORMAL用例未改动。

gen15从8ef15c3f干净源码完成57 producer步骤与原Native门，source_inputs_unchanged=true；raw SHA256 74b6dad078032cf0c54c2f568875a0d93494c430e86020ec1ea1e95adb8051d4。主链Guest观察已取得SYSTEM9 Ready，Namespace完成结果仍待观察，不计M1或10秒通过。


### gen15主链推进到PM StageProcessSelf；修复旧权限掩码

gen15 Guest取得SYSTEM9 Ready，但467.699503s以Root11公开ProcessExitDeclare `[2,5,15,0,0,0,0,2]`终止，FAIL/timed_out=false/inputs_stable=true。状态5为UnsupportedOperation、stage15为LaunchAuthority（不是StaleHandle）。最近64条公开调用中PM对StartPermit op3（StageProcessSelf）返回11 InvalidDescriptor；随后PM返回TargetFailed，Assembler清理Process时Close返回5，掩盖原始Stage失败。实际工件/tmp/scriptos-m1-d140-gen2026102915-observer/。

Terminal的已批准CoreInitialPlan允许Snapshot|ObserveNormalWorkspace；shared Namespace codec和原packaging source已表达该权限，Lifecycle的StageProcessSelf却仍只接受Snapshot|ByteChannel。这一消费者遗漏会在匹配原namespace_birth.plan之前返回InvalidDescriptor。本次只将ObserveNormalWorkspace纳入原掩码，并与ByteChannel一样要求已有普通Namespace birth；原target slot、完整grant bounds与保留plan精确比较不变，没有新增权限来源或名单。定向Stage用例在旧production返回InvalidDescriptor，修复后1 passed，覆盖无birth拒绝、错slot拒绝、匹配原plan可stage；日志/tmp/scriptos-m1-stage-observe-normal-{red,green}.log。

独立债务：PM TargetFailed后的Assembler Process Close调用在本次观察中为UnsupportedOperation；本项先修使TargetFailed发生的真实Stage拒绝，未把清理失败吞掉。尝试扩充原typed-transfer场景时，其既有InvocationPolicyRegistry容量夹具在到达Stage前即CapacityExhausted；已恢复该测试，未迁移夹具或放宽生产容量。

gen16（e8eaebef）完整57步及原Native门通过，source_inputs_unchanged=true，raw SHA256 a4a113526a8d949c36926172ea2202fb0b86b32a577de342069e3db8ab9d0c1d。无调试器/零断点冷启动10.035544s仍无trusted console，按自有PID关闭；/tmp/scriptos-m1-d140-gen2026102916-cold-bench/。故取消Kernel重复验证后仍未达到10秒，不能计M1或性能目标通过。已知该镜像尚无本Stage权限修复，不重复运行其相同失败主链。


### 内存导入流按记录编码，取消按字段/字节重复构造

gen16的另一次10秒启动阶段采样只启用QMP，未启调试器或断点，且有并发构建，因此不计计时验收。10秒时CPU已在VS S内核（stvec=0），pc=0x5331cd82、gp=0x53091800；按实际ELF __global_pointer$=0x800得到kernel base=0x53091000。PC RVA0x28bd82在memset，RA RVA0x210e0e在BootMemorySubstrateStream::canonical_transfer_digest。资料/tmp/scriptos-m1-d140-gen2026102916-startup-sample/。这是单次阶段样本，不冒称整个启动的耗时分布。

代码确认原digest每取一个word都会重新调用对应record encoder，原页writer每取一个byte又调用一次word encoder；同一52/24/19/16-word记录因字段和8字节重复构造。新stream_words沿用原header/四类record encoder，单次返回该记录剩余word；digest按原全局index顺序消费，actual gateway一次填充整页，记录被页切开时只为两段分别编码。所有字段、reserved零、首末页边界、完整摘要与后续HS session检查保持。没有新缓存、持久state、账本或协议；原逐word/byte实现只在cfg(test)保留作字节差分oracle。

真实gen16九根Source Host初始化覆盖所有导入页、每个byte与原oracle相同，同时通过原导入/Ready/普通取消重放用例：1 passed/61.98s（/tmp/scriptos-m1-import-record-stream-differential.log）。一次窄对抗性复核未发现分段、hash index、reserved零或tail差异。未将Host用例时间计为Guest启动性能。Stage权限修复的原Move/Delegate原子测试也1 passed（/tmp/scriptos-m1-stage-observe-normal-existing.log）。

gen17（b19d4a28）完成原57步与Native门，source_inputs_unchanged=true，raw SHA256 df6956c5b9e78cdc172d7916c5eb644c681f7bf506d80e15ffbe034345443518；其Guest主链观察已开始，结果待完成。gen15/16编译target及临时RV64 check target已清理，释放约6.7GB，保留实际产物与/tmp/scriptos-m1-d140-gen15-gen16-target-cleanup.json收据。


### gen17确认Stage成功，Commit仍遗漏同一ProcessSelf权限

gen17观察577.041751s结束，FAIL/timed_out=false/inputs_stable=true。原StageProcessSelf已返回Success/2，StageHandles返回Success/6；随后PM StartCommit的公开返回是`[0,2,12,7]`（传输Success、TargetFailed、epoch12、OperationDenied），最后仍被Assembler Process Close的UnsupportedOperation掩盖。原失败资料/tmp/scriptos-m1-d140-gen2026102917-observer/。

追到StartCommit staged-grant准入的capability::preflight_initial_handles_for_process，仍有同一旧Snapshot|ByteChannel掩码。本片只补ObserveNormalWorkspace一个bit，生命周期Stage对原namespace_birth精确计划的约束保持。原新Stage测试延伸到真实staged table的Commit preflight：旧production返回OperationDenied，修复后1 passed（/tmp/scriptos-m1-commit-observe-normal-{red,green}.log）。未把TargetFailed或Close错误改为成功。

gen18（54af2fe7）原完整producer/Native门通过、source_inputs_unchanged=true，raw SHA256 11bc9f383033a7153c2201de8e4d85d00548f9e9a6a7ed82b3782807575ff142；包含记录编码优化，尚无本Commit掩码修正。无调试器控制台采样已在10.026352s判定目标未达，后续QMP只取寄存器、不改Guest；10秒PC定位到validate_live_page，另有独立热点待分析。不把本轮计为10秒或M1通过。


### 删除启动页摘要中的重复前缀唯一性扫描

gen18无调试器10秒采样PC在validate_live_page；源码末尾每校验一页都再次扫描所有前序BootResidentPageFact，且被完整journal/root digest重复消费，形成O(P²)。已追到原事实链：PreparedResidentSlot只从Vacant槽线性铸造ResidentPageId，token被消费至Materializing/Live；唯一journal写点是commit_boot_content的原fact。HiveBase Acquire按BOOT_PRIVATE_RESIDENT_ARENA_BASE + 同一resident_slot * PAGE_SIZE产生GPA，arena来自FrameLedger唯一workspace extent，kernel以原token接回receipt。因此不同live token的id/GPA唯一性已由原owner保证。

本片只删除该前缀重复扫描，保留本页identity、operation、content digest、gva/mapping/security class、内容策略/封存事实等原核对，不新增缓存/索引/状态。原boot_slot_hint_wraps_at_capacity_and_reuses_aborted_vacant_slot用例1 passed（/tmp/scriptos-m1-unique-resident-slot.log），窄范围来源审查确认slot与GPA投影关系。后续实际镜像继续验收，未声称10秒通过。

gen18控制台观察300s仍无prompt，已结束自有Guest。30/60秒的QMP样本（按10秒已知kernel base而非Native gp）均落在VmCore::leaf_attachment；现有lookup每次扫描全部20480条叶记录。该阶段的检索成本另项处理，不通过新增owner或放宽实际PTE/owner匹配处理。


### 原VM稀疏叶记录按location定位

gen18无断点运行30/60秒采样均在VmCore::leaf_attachment（kernel base以10秒尚无Native调用时的gp推得，进入VU后不可再把Native gp当kernel base）。该函数原本每次查一个location都遍历全部20480槽，甚至已找到目标后仍继续扫完整数组。

现有leaf_attachments数组改为按packed table/slot的混合键放置；原effect-free空槽容量预检和所有token的attachment_index保持。新增一个最大探测跨度作为原数组的派生查找元数据，只增不减，删除仍清原槽，查找跨空洞并核匹配记录；没有迁移活记录、第二张owner表或按物理resident数收窄leaf容量。保留同location重复、无效owner、PTE与owner不符、reserved/retire/resume、耗尽/abort等原错误语义。

原VM用例加实际碰撞/删除洞/槽复用回归，共76 passed（/tmp/scriptos-m1-vm-location-probes.log）。两处旧测试同步数组布局假设：corrupt注入先取实际映射槽，retained walk按集合而非偶然的插入顺序比较；原重复注入同时覆盖其索引跨度，仍要求Corrupt。窄对抗复核确认容量预检后索引槽仍稳定、删除洞不会使查询提前终止、零容量在取模前拒绝。

结合前述启动页线性唯一性修复，用真实gen19九根Source再走Host启动/导入逐字节差分/Ready/普通取消重放，1 passed/6.86s（/tmp/scriptos-m1-vm-location-probes-actual.log）。上一轮同类Host路径61.98s；这仅为Host证据，不当作Guest10秒验收。gen19（8f00c2f6）原完整producer通过、source_inputs_unchanged=true，raw SHA256 883b334fad1ad1eaf74abdee5f46ba1f08f440c721d3e55a7c7348f6de2daa59，其主链观察正在运行。


### gen19/20推进至普通UART，Ready描述符仍从Secret栈快照

gen19原Namespace观察结束：FAIL，446.694649s，timed_out=false、inputs_stable=true。停止点是formal_handle_dynamic_terminal的D90 preflight（formal_runtime.rs:6697）。旧保存的current_public_call不是本次退出的可靠进程身份；不据此诊断Terminal或栈溢出。

gen20（3522f459）完整producer/原Native门通过，source_inputs_unchanged=true，raw SHA256 1d299d0667d8f27bd1f743140509d4555e92858774d18e90362cfc8a97108a3e。无调试器冷启动10.030651s未出现trusted console；仅QMP读寄存器的10秒样本在MemoryControlBulkProfileBinding::from_materializer/capture_runtime_bulk_profiles。该目标仍未达成。

随后独立只读动态终止探针取formal_handle_dynamic_terminal入口的本次NativeTrapFrame：cause=ExitDeclared、actor=ProcessSelf、status=12（InvalidUserBuffer）、scause=8、sepc=0x3006de852、Native ra=0x3006dc18a。与所有交付普通ELF ecall位置匹配，仅UART的RVA0x3852匹配（基址0x3006db000，ra RVA0x118a是process_exit_declare调用后的unimp）。这不是栈异常。原资料在/tmp/scriptos-m1-d140-gen2026102920-terminal-probe/；工具源码及SHA记录在/tmp/scriptos-m1-gen20-dynamic-terminal-probe-tool.json。探针不作为冷启动计时证据。

UART的ReserveDeviceLayout使用inline请求，DeviceMap已转存Ordinary页；遗漏的是随后report_node_ready_with直接快照局部描述符，而UART栈按原机器策略为SystemSecret。普通字节I/O与结果copyout允许Secret；只有控制快照明确要求Ordinary。修复复用Terminal已有公共描述符桥接代码，提取至boot_invocation供两处使用；UART Ready从原独占control_page取快照，不改变内存分类/权限/结果门，也不增加重试。D90 preflight失败作为次级退出问题保留跟踪。

gen19/20自有Guest/probe均已结束，清理两轮target释放6,569,857,931字节；保留原Source、产物、日志和/tmp/scriptos-m1-d140-gen19-gen20-target-cleanup.json。

UART原4项加Ready Ordinary指针/规范描述符/Start/Wait/TakeResult/Close/清零回归共5 passed（/tmp/scriptos-m1-uart-public-tests.log）；旧设备等待fixture仅补当前Clock ABI非零频率。Terminal原enrollment实际wire/typed cleanup回归1 passed（/tmp/scriptos-m1-uart-public-terminal-tests.log）。实际镜像待下一轮验证。

UART修复6c1a93d5按原producer的stop-after-ordinary重新产生14份签名包（gen2026102921，source_inputs_unchanged=true）。原derive-service-inputs导出SYSTEM SourceId 10238b4d361a776f2417c67b70232fc323aa7545736df4ae288aaa16f5078b9c、complete SelectionId 2f61248b5cc93dd3b6f01baffada08985f8dcd0dc2afafd6eaf21417d611476b，长度30007、owner limits与部署顺序不变。NORMAL Source/Selection未变。同步独立SYSTEM pins与同源2226字节catalog；原root-profiles（当前checkout重编译producer）比较通过，输出/tmp/scriptos-m1-d140-gen2026102921-root-profiles-check。实际Identity/Credential/Environment/VFS链接窗口偏移仍与原批准值一致。下一轮完整producer与Guest待验证。


### gen22原UART修复镜像与HS陷入重复扫描

gen22（bd600915）完整57步producer及原Native门通过，source_inputs_unchanged=true，raw SHA256 5d6e91ce7c31bfe3b5152e7385be718f0dc9340b5add5f71d6e9215eaa7b7129。无调试器/无断点冷启动在10.009377s判定目标未达；300.020996s仍无trusted console，Guest未自行退出，随后回收本轮进程。原QMP寄存器/事件/串口保留于/tmp/scriptos-m1-d140-gen2026102922-console-profile/。不能以此声称UART实际Ready或M1通过。

1～30秒逐秒只读样本多次落在HiveBase DeviceGStageBackend::leaf_table_is_exact（3/26/28/30秒）；该函数逐512叶槽扫描32项owner数组，而且BootWorkspaceGStageOwner::matches_trap_provenance在每次Guest请求都调用它及topology_is_exact。只移除trap provenance中的两次全表核对，保留workspace/root与GenerationGStageShootdownAuthority的Published、当前hart active/resident/schedulable等原owner检查。

已沿唯一production构造追到PreparedKernelExecution::take_device_gstage_tables：未发布的独占KernelGStageTables extent以move-only target交给BootWorkspaceGStageOwner，Guest普通页映射不含G-stage backing；所有设备branch/L0写点在构造及map/unmap。原构造/handoff finalize、prepare/commit map/unmap对topology/整表/目标叶的检查保持；未新增状态、缓存或开关。窄只读复核未发现非owner写入或Guest可写别名。真实RV64 formal-boot+c4-memory-import库check通过（8.80s，/tmp/scriptos-m1-gstage-owner-check.log）。普通Host cargo测试因既有sbi-rt无条件RISC-V内联寄存器在aarch64编译失败，未当作测试通过。

gen22进一步原Namespace主链观察正在/tmp/scriptos-m1-d140-gen2026102922-terminal-probe/进行；只读探针取本次NativeTrapFrame和D90结果a0，RVA由交付ELF nm/disassembly推得，原verifier主链判断保持；工具SHA在/tmp/scriptos-m1-gen22-dynamic-terminal-probe-tool.json。gen21 ordinary target已单独清理1,618,013,725字节，保留/tmp/scriptos-m1-d140-gen2026102921-target-cleanup-receipt.json与全部产物。


### 复用原导入记录块批量输入摘要

gen22前10秒样本中，6/7/10秒直接处于BootMemoryImportTransferHasher::update_word，8秒caller为BootMemorySubstrateStream::canonical_transfer_digest。此前只消除了每word重编码整记录，仍逐8字节调用Hasher.update。此次在原TransferHasher加固定256字节局部块的update_words(first_index, words)，保留原LE字节顺序并按全局index排除原TRANSFER_DIGEST区间；原canonical_transfer_digest直接消费既有stream_words块。无新增持久状态/缓存/模式，不变更wire或摘要域。

旧update_word保留作独立对照及原其他consumer。新差分用例覆盖非零起点、排除字段、32-word块边界与分段调用，shared boot_memory_import定向10 passed。用实际gen22九根Source再走Host启动、导入逐字节差分、Ready及普通取消重放，1 passed/6.49s（/tmp/scriptos-m1-batched-import-actual.log）。该Host耗时不当作Guest10秒证据。新的完整镜像与冷启动仍待验证。


### UART Ready闭合，下一失败候选收窄至Identity启动

gen22原Namespace观察900.291061s结束，FAIL/timed_out=true/inputs_stable=true。九个SYSTEM根Ready后只见LaunchNode3（UART）与LaunchNode5（Identity）、一次UART ReportNodeReady和大量ObserveNode3(epoch11)，没有新的dynamic terminal或D90结果。该轨迹不能把“请求被接收”当作Ready状态成功。

另用交付Assembler ELF函数地址与实际BootRootReady ecall RVA0x311a定位Native owner，关闭前序通用观察断点后只读记录原函数返回：record_loader_node_ready(operation2,revision1,instance7)得到Ok(epoch11,sequence1)；随后三次observe_loader_node(selector1,revision1,instance5,node3,epoch11)均返回Ready/sequence1。因此UART Ready原状态确已闭合。资料/tmp/scriptos-m1-d140-gen2026102922-node-ready-probe-v2/，工具SHA /tmp/scriptos-m1-gen22-node-ready-probe-v2-tool.json；它刻意在第三次查询停止，非SYSTEM9或Namespace正式PASS。

代码返回路径复核：node-bound run_selected_launch既可能在MM输入交付Terminal（Settled/NoCreator）后返回None，也可能在PM TargetFailed并完成本地收尾后返回None；两者经Namespace Unavailable令Loader将Identity置Failed。Credential Requires Identity，Terminal Requires Credential和UART，因此只剩UART被反复Observe符合该失败形态；当前尚不能据此判定是哪一条None路径。继续只读取启动终态，禁止把推断写成实际错误状态。

前两项诊断工具问题均不归因于Guest：初版Native探针误取通用invoke ecall而非Ready内联ecall，已终止且保留disposition；PM探针初版缺default config符号，第二版在S-mode/SUM未开放时读取用户输出页失败。后续改从交付ELF取符号，并在原Native返回PC读取调用者输出，不修改Guest寄存器或内存。原坏工具收据与日志保留，不作M1证据。


### Identity 实际栈落入 supervisor L2 保留分支

gen22 Native 返回点探针配对 Assembler Start/TakeResult：仅 Loader、UART 出现 PM StartOrdinary 并成功；Identity 尚未到 PM。MM creator3 输入完成后返回 Settled，并非 PM TargetFailed。进一步在实际 MM 函数返回点读取结果：namespace IDs 预留成功，complete_checked_layout_with 返回 Kernel OperationDenied，prepare_ordinary_runtime_layout 未被调用；原 Cancel 将错误折叠为 Settled。资料分别为 /tmp/scriptos-m1-d140-gen2026102922-start-results-probe/、/tmp/scriptos-m1-d140-gen2026102922-mm-finalize-probe/。这些诊断刻意在既定观察点停止，不作为正式主链 PASS 或冷启动计时。

最后只读 MM expect_exact 参数取得精确失败请求 [10,3,5,0,...]，即 creator3/slot5/page0 PreparePage。此前四个 image window 和 startup slot4 均已安装；PrepareLayout 中 slot5 栈基址为 0x7db3e000，位于 L2 slot1。该镜像 Kernel 基址 0x5b499000，共享 supervisor 分支占用同一 L2；VmCore::reject_supervisor_l2 因 ReservedSupervisorRange 返回 OperationDenied。原 MM 新建本地 VirtualLayoutRegistry 却把整个 PAGE..Sv39 user end 当作分配域，未排除 supervisor 分支。这不是栈容量、重试耗尽或权限校验过严。精确请求资料 /tmp/scriptos-m1-d140-gen2026102922-mm-command-native-probe/，工具源码摘要 /tmp/scriptos-m1-gen22-mm-command-native-probe-tool.json。

修复只统一 MM ordinary 分配窗口的下界为 0x80000000，避开当前 bootstrap/device 与 Kernel supervisor 的低 2GiB。image/deps、stack（含 guards）、StartupData、environment、SealLayout 和 runtime layout 后续匿名分配共享同一下界；不改 Kernel 保留分支规则、栈页数或重试。另一次诊断在九根 Ready 前停于 formal_runtime.rs:12838 的 active workspace progress，单独保留于 /tmp/scriptos-m1-d140-gen2026102922-mm-finalize-command-probe/，不混入本次确定的栈冲突修复。

真实 gen22 签名 Identity plan 固定 seed13 的回归重演旧分配域，栈 guard_start=0x59ccf000，确实落入 supervisor L2 slot1；同一 seed 经修复后的 CheckedImageLayout::place，全部 initial_regions 及 guards 均位于 0x80000000..Sv39 user end。原 actual_source14_loader_entry_and_identity_geometry_match_producer_inputs 用例 1 passed（/tmp/scriptos-m1-source14-stack-geometry-green.log）。旧 synthetic complete_checked_layout_retains... 在 assembler_catalog_tests.rs:1608 的旧 Manifest fixture 即失败，未进入本次布局代码，不扩大修复。三处 Native sort 源文件 pin 在复核无 sort/递归/数量边界变化后精确更新。

gen23（257ad3d9）新普通产物在原 root-profiles 独立选择比较处拒绝：native source differs from independent pre-ELF machine selection。原 derive-service-inputs 导出 SYSTEM SourceId 786e5d7a29d911fc00e4b5d1258caa46c524cb71af1f48f5a9340abd8df7411f、complete SelectionId c1efd092b122a2ca2780e1999662c49fe60185a23461519aa68c598a329aa25b；SYSTEM 长度30007、owner limits、部署序号不变；NORMAL Source/Selection未变。实际 UART、Terminal、Identity、Credential、file-actions manifest 更新。首次更新 SYSTEM pins 与 catalog 后仍因遗漏独立 CatalogBinding 的 ObjectId/commitment 两字段而被原 root-profiles 拒绝；该次不能写为通过。随后同步原 derive-service-inputs 的104字节 binding 中对应两字段并重编译 Host producer，再次检查结果另记。逐交付 ELF 核对 Identity、Credential 三窗口、Environment、VFS 链接偏移均未变；不修改其批准值。gen23 未完成镜像，不作启动计时证据。

补齐 CatalogBinding 的两字段后，原 root-profiles 比较实际通过，输出 /tmp/scriptos-m1-d140-gen2026102923-root-profiles-check-v2。


### 运行期健康预检复用物化时的根输入认证

gen22 第24秒样本落在 boot_root_input_digest。热路径 preflight_formal_execution_start / scheduler target / yield / wait 反复调用 preflight_user_execution_admission → preflight_published_health → validate_published_root_consistency，对每个 canonical root 再哈希固定输入和 DMA/Bulk profiles。begin_in_place 唯一从认证 Source 写入 blueprint；record_root_materialized 与 commit_verified_resident_set 在最初接收/提交时已核对 root_input_digest，运行期无 blueprint 或 root receipt 合法改写者，只有 generation 清除。

仅删除 published root consistency 循环内这一条摘要重算，保留最初两处认证及当前 root identity/generation/bundle/lease/dependency、Ready/termination、PM/MM 等原状态检查；不增缓存、状态或开关。原 published_health_validator_ 四项通过，含成功矩阵、handoff/progress/provenance/lease/MM publication 错误拒绝。另原 user_execution_admission_ 定向结果见 /tmp/scriptos-m1-root-input-admission-tests.log。普通首次 Host 命令遗漏必需 manifest 环境变量，编译失败未作通过；补齐 gen22 实际 manifest/artifact 环境后的用例通过（/tmp/scriptos-m1-root-input-health-tests.log）。Guest 计时待新镜像。


### gen24 冷启动未达标；运行期准入改为消费发布结果

gen24（953da42e）完整 producer/原 Native 门通过，source_inputs_unchanged=true；raw SHA256 3df82b2b0663af925c51110d4705c138151d252ea3a3ea566efeed3ac4f6d7b2。纯冷启动无 debugger/breakpoint/QMP reads，10.003487s 未达，60.028941s 仍无 trusted console，随后正常回收自有 Guest（/tmp/scriptos-m1-d140-gen2026102924-console-cold/）。另一次30秒 QMP采样仍未出现控制台；其第28秒落在 validate_mm_handoff_ready_facts，16/27秒为 HandleTable snapshot/hash_capability。SYSTEM Kernel base=0x54c6a000，NORMAL=0x418bd000；必须按对应交付 ELF 解释样本。MM Finalize诊断180秒超时，仅已观察八根 Ready，未到 Assembler Ready/MM creator，不作 Identity修复的 Native通过证据（/tmp/scriptos-m1-d140-gen2026102924-mm-finalize-probe/）。

运行期调度、yield/wait、terminal provenance 原本反复完整审计同一 generation 的全体 roots、PM/MM handoff 和摘要。改为 preflight_published_health 读取现有发布 phase/generation/policy_generation；两个 terminal helper 复用同一前置并保留所选 StartFact 的完整重绑定。最初物化与原生命周期状态转移的完整 consistency 保持，未增缓存、位图、模式或另一本账。只读对抗复核确认 Active/Unhealthy 阶段无合法 blueprint/root receipt 改写者；当前 execution、root/process/thread/launch/layout/lifecycle/address-space/context/ABI/sequence/subject/issuer、终止事实及 PM D90 barrier 均仍由当前 owner/caller 检查。

定向 admission 4、idle 3、terminal 4、published health/audit 6 项通过，共17项。测试合同同步：直接改写 kernel 私有拓扑的检查归原完整 consistency audit，重复的 terminal topology 注入用例删除；执行准入测试改为真实仍需拒绝的 foreign policy generation。初跑 terminal 中该旧合同用例失败已保留逻辑说明，不以删测试冒充原合同未变。其余 selected StartFact、终止和PM/MM身份路径未改。日志 /tmp/scriptos-m1-published-{admission,idle,terminal,health}-tests.log。Guest 秒级目标和 M1仍未完成。

已清理失败 gen23 Cargo target 和用毕 gstage owner check target，释放1,738,226,107字节；保留 /tmp/scriptos-m1-gen23-check-target-cleanup.json、所有源代码快照、交付产物及日志。


### gen25 未就绪；MM 复用实际 Source 的 Kernel 封存事实

gen25（7d61fd3a）完整 producer/原 Native 门通过，source_inputs_unchanged=true，raw SHA256 b67d7cc2ac7902799ef3c77e889cfabff3705a91c2fea3995a0e87ba843e8c4b。纯冷启动10.038155s 未达，60.012308s 仍无 trusted console，自有Guest随后回收（/tmp/scriptos-m1-d140-gen2026102925-console-cold/）。另30秒QMP采样不作冷启动达标证据。SYSTEM base=0x4d113000，NORMAL=0x49fc4000，后者必须用NORMAL交付ELF解释。新的 MM finalize 诊断只等实际 MM RootReady 即挂 Native函数断点，取消其余根 Ready 观察（原 restore 断点也只在 pending Ready 时启用，并非每次trap都观察），读到 creator3注册或取消后即停止；不冒称原九根门通过。

MM 原 check_held_with 在每个普通 launch 前对所有 code/publication Source 再发起480字节逐块内容读取。Kernel objects_sealed_cache::hash_page 在原 immutable write intent 下对全部内容累计 BLAKE3；prepare_seal 核 hashed_pages 和完整 object_hash，finish_seal 确认每页原 resident backing 已 Sealed；objects_sealed::observation 只对 Sealed且实持引用的Source开放。原 authorize_source_read 继续核当前handle、read grant、deadline、revocation。MM 自己重建组合计划时已把输入字节绑定同一对象摘要，因此创建前读取各实际持有 Source 的固有 observation，完整比较 ContentBinding 即足以关联同一封存内容。删去 MM 第二次整份 READ_CONTENT，不信任转发 observation，不改首次封存或后续映射/Source所有权。D140同步明确这条验证传递。

更新原定向单测：合法内容/绑定，10项绑定字段漂移、零seal generation、Kernel错误、短结果与非canonical结果，所有case均只允许一次实际 READ_OBSERVATION，1 passed（/tmp/scriptos-m1-mm-source-observation-transit.log）。同步原普通创建测试的Source服务fixture为observation完成计数/最后绑定损坏，不保留重复payload读取的旧合同。Kernel原 source_observation_uses_current_owned_grant...与actual_write_intent_hashes_prefix_once...各1 passed，分别覆盖持有grant/custody及分块哈希/拒绝替换/封存前置。精确更新两处Native sort源码pin，原13项门工具测试通过。未运行大范围无关测试；M1和10秒目标仍待Guest结果。


### gen26 真实失败与 workspace-memory 消息去除零尾哈希

gen26（d6f14790）完整 producer/原 Native 门通过，source_inputs_unchanged=true，raw SHA256 e8ef1564056270c64b93534aa0ccd02038d1d453ad4f73de69d91fbee5a29530。一个无 debugger/breakpoint 的持续Guest从启动前10秒无采样，之后15/20/25/30/45/60/90/120/180/240秒读寄存器；未出现 trusted console，300.000298s 回收。180/240秒PC均为 SYSTEM formal_runtime_stop，ra落在 dynamic terminal D90预检后的stop调用点（交付ELF rva0x1a4e80），因此本轮是实际主链失败，不能把300秒称为“完整启动耗时”。SYSTEM base0x58e5d000，NORMAL base0x4ae4b000；此前用SYSTEM符号解释NORMAL样本的结果不采信。资料 /tmp/scriptos-m1-d140-gen2026102926-console-mainline-profile/。后续窄 Native探针直接观察动态ExitDeclared及MM各创建结果。

workspace-memory消息页4096字节，但encode_fields所有语义字段止于304；parse_digest_verified原本即先拒绝[304,4096)非零，再核message。真实cache/private页数据在独立scratch/data plane中，由原payload_digest绑定，不在消息尾部。统一升单一v10（SOSWMG10/domain v10），message只哈希304字节有效字段且MESSAGE位置继续视为零；两个专用构造器复用同一digest，去掉重复零尾循环，普通request/write构造临时缓冲也收至304字节。物理传输页仍4096字节，保留尾部拒绝、payload完整摘要与所有owner/grant/state检查；不增兼容路径、模式或缓存。

只读字段/所有权复核与两端搜索未发现独立版本硬编码；共享codec定向16 passed，覆盖v8/v9拒绝、全部当前形状和cache/private payload绑定；变更尾部并重算v10摘要仍NonZeroReserved，变更真实字段未重签仍InvalidDigest。双端实际Guest与秒级结果待新镜像，不能由减少哈希字节推定达标。


### 普通服务 Ready 统一复用现有 Ordinary 页

静态复核发现 UART 原遗漏仍存在于 Credential：report_node_ready_with 在局部栈编码描述符，Credential/Terminal/UART 的机器策略配置Secret栈，SnapshotControlBuffer要求Ordinary。Credential report_ready_with明确忽略已有identity_page。更正之前的概括：Identity、Environment、VFS没有Secret栈策略，不能声称它们同样因Secret栈失败；这些调用者为共用同一显式control_page入口而传入已有页，Shell使用原已传入的静态control页。

共享report_node_ready_with新增现有control_page参数，直接复用原snapshot_public_descriptor，统一完成public descriptor快照及清零；UART去掉外层重复桥接，其他五runtime和三个entry仅传入已有页。不增页、分类例外、校验或重试。调用点均在原recover/recovery成功返回后，Raw transfer已结束；Credential保留unsafe pointer的既有owner合同并实际使用该页。原UART5项通过，覆盖相同统一helper的实际descriptor地址、wire、Start/Wait/Take/Close和清零（/tmp/scriptos-m1-unified-ready-tests.log）。仅凭静态错误模式不认定它就是gen26的实际退出来源，Native主链继续观察。

gen26第一轮窄诊断尚未到MM普通creator，即在progress_formal_local_workspace_request的错误返回后停机（SYSTEM ra rva0x1a6ea6），与纯Guest的dynamic D90停止点不同；不能混称同一故障。继续只在该实际错误分支读取return buffer，并同时观察NORMAL/SYSTEM动态退出；工具源码及结果仍保留在各自外部目录，不修改Guest状态。


### Identity 栈真实越界与 Credential 原位初始化

gen26第二轮窄诊断已观察 creator1/2/3 的 reserve、complete、register 成功；creator3 complete结果包含原address-space slot11，register返回Ok（255），证明原Identity L2冲突已修复。随后SYSTEM动态终止捕获 cause3/actor1/status15、sepc=0x1ea748493c、ra=0x1ea748de52、sp=0x789dca1d0、stval=0x789dca258、scause15。交付Identity ELF唯一对应base0x1ea7484000，PC RVA0x93c为RecoveredHistory::recover内 sd a1,0x88(sp)，caller RVA0x9e52在identity_raw::recover；故障地址正为sp+0x88。该函数交付.stack_sizes单帧33920B，已超过原4页/16KiB普通栈。这次是实际栈越界，不再归因于保留分支或Secret页。资料 /tmp/scriptos-m1-d140-gen2026102926-progress-terminal-probe/；工具占位替换误把DYNAMIC_TERMINAL日志标签变成1723856，但JSON字段和精确指令仍可独立核对，未影响Guest。

统一普通栈改为原常量64页/256KiB，保护页和权限规则不变，不增配置或重试。真实gen26 Identity几何用例通过，且保留原seed13/旧4页重演L2冲突的因果控制，不能因新栈尺寸改变旧回归输入。原Native sort精确pin更新，工具13项通过。

同一交付Credential入口单帧190272B；原ptr::write(state, RecoveredHistory::new())在栈上反复构造约96KiB状态，尽管已有独占classified state区。仅增加原位字段/逐record初始化并让entry使用它，避免完整Self临时副本；不新增状态区、缓存或校验。Host堆上MaybeUninit初始化用例1 passed，核完整空records/count/summary/store（/tmp/scriptos-m1-credential-in-place.log）。新交付ELF帧大小和真实主链待重新构建。gen27仅为a5e39bdb的Ready页普通产物，不包含后续Credential初始化变更，不挪作最终输入。


### gen28 普通产物：Credential入口栈帧实际降至5KiB

gen28（8d7aa931）原stop-after-ordinary产生14份新签名包，source_inputs_unchanged=true。交付Credential .stack_sizes中credential_main从gen26的190272B降到5120B，确认原位初始化确实消除了入口大临时副本。逐符号检查Identity read=0x29000..0x2a000，Credential state/raw/identity=0x44000..0x5c000/0x5c000..0x5d000/0x5d000..0x5e000，Environment raw=0x1a000..0x1b000，VFS raw=0x75000..0x76000；原机器偏移不变。

原derive-service-inputs产出SYSTEM SourceId 8575533274b0c2ee54e29fb05c7ac3500dd1f53ebfb5c01993d544355c10cc0f、complete SelectionId eaf19f4eb1d099d264fb8fcba1cd2efeb79f82a2e01f6b1713d48347edcd1e70；NORMAL SourceId 35e46ec4d7abfc0f794f409cefdf8cdd0de602312147483774da9c80774afab5、complete SelectionId d6ca69c6e1e66b0a20b001dcbac83ec08e4fe970e2a7e603d5f6b63c46425dca。长度30007/15323、owner limits和部署序号不变；同步四个ID、同源catalog及CatalogBinding两摘要。当前Host producer原root-profiles比较实际通过（/tmp/scriptos-m1-d140-gen2026102928-root-profiles-check）。新完整镜像及主链/计时待验证。

清理已结束gen24/gen25/gen27 target，释放文件分配字节8,228,544,512；保留 /tmp/scriptos-m1-gen24-gen25-gen27-target-cleanup.json 和全部source/output/log。


### gen29 完整镜像的实际冷启动仍被主链错误阻断

gen29（64d581e5）完整producer与原Native门通过，source_inputs_unchanged=true；machine.raw SHA256 24ce37ae7eafc147777bc0670cf9bac7bd0537458133bc76341b2a51cb8b38e5。主链驱动在Popen前计时，启动后前10秒无debugger或QMP采样；以trusted prompt接受enroll并返回User提示作为控制台可操作的判据。10.007133s仍未就绪；90/120/150/170秒寄存器均停在SYSTEM formal_runtime_stop，180.003995s结束观察，180.014237s完成清理。没有控制台响应，180秒不是完整启动耗时，M1与10秒目标均未完成。记录 /tmp/scriptos-m1-d140-gen2026102929-mainline-smoke/。

窄Native诊断分两种实际交错：progress请求失败分支的return buffer为[2,11,...]，11是InvalidDescriptor，尚需区分Request::decode与当前通道绑定不匹配；另一轮creator1/2/3 complete/register均成功，随后Identity调用ProcessExitDeclare，status14是ResourceExhausted，PC对应其fail helper，尚需读取stage和MM结果。两者不能混称同一故障。诊断输出 /tmp/scriptos-m1-d140-gen2026102929-{identity-result,progress-terminal}-probe/，不作为冷启动计时或完整Guest门通过证据。


### 匿名 resident 页按原 arena 哈希放置

gen29请求RX诊断v2在约165秒主动停下，PC=0x598d59cc，对SYSTEM交付ELF RVA0x1649cc，落在ResidentPageAuthority::anonymous_page_owner扫描全20480槽的循环。v3约180秒停在NORMAL SBI idle，未重现请求错误；没有新的完整启动耗时或RX解码结论，不能据此消除先前InvalidDescriptor。各probe输出保留在 /tmp/scriptos-m1-d140-gen2026102929-request-rx-probe{,-v2,-v3}/。

reserve_anonymous_page是唯一匿名identity新建入口；改为按(BootGenerationId,MemoryObjectId,page_index)在原pages arena线性探测空槽，保留ResidentPageId槽/代次。只增加单一anonymous_probe_span，删除后不收缩；owner/reserved/page精确查找跨越空洞及非匿名占位。Live、Detached、BulkRevoked继续原位转换，操作ID仍由实际槽身份核对，不增所有权索引、缓存、模式或重试。对抗复核确认无其他合法插入/搬移路径。原owner拒绝同探测链重复；任意内存破坏写到哈希链外的伪副本不再由每次热路径全表发现，测试注入相应改到有效探测链。

fault匿名13项与MemoryControl匿名事务51项通过，共64项，含碰撞/删除/重用/零容量及现有大于16页preserve、decommit/refund、终态custody、source解绑/replay。初跑一项因旧测试夹具仍哈希4096字节而InvalidDigest失败；仅将其re-sign消息范围同步为现行v10 canonical 304字节后全部通过。日志 /tmp/scriptos-m1-anonymous-hash-tests{,-v2}.log、/tmp/scriptos-m1-anonymous-hash-memory-tests-v2.log；第一次MemoryControl过滤路径无匹配，不计通过数。真实Guest结果待新镜像。


### gen30 冷启动仍在请求处理错误分支停机

gen30（1cbf7500）完整producer与原Native门通过，source_inputs_unchanged=true，machine.raw SHA256 5de1a8b55d058d5b4aebf87e6bf0ec50baee214d9c004ef1c013dde2168bfdb7。冷启动10.007523s仍无可操作控制台；15秒PC在SYSTEM prepare_bounded_current_user_range，30秒HS restore，60秒HS prepare_local_channel_pair；90秒PC=SYSTEM base0x52d0c000+0x190ecc，ra=base+0x1a7560，交付ELF指向progress_formal_local_workspace_request错误后的formal_runtime_stop调用。90.565949s回收，没有完整启动耗时，仍未达标。输出 /tmp/scriptos-m1-d140-gen2026102930-mainline-smoke/。

第一次迟接GDB时CPU已从采样的SYSTEM切到HS/NORMAL（GDB pc=0x802018f0/satp=0），故stopped-rx.bin全FF只是错误上下文地址的读取，不能用于Request解码或认定RX损坏。诊断驱动已改为确认stop后hbreak该实际SYSTEM PC并继续至命中，再读取。另一窄诊断180秒只看到MM creator1/2 reserve/complete/register成功，未到Identity，不计完整门通过（/tmp/scriptos-m1-d140-gen2026102930-request-rx-probe/）。前述gen29 ResourceExhausted的实际阶段仍未确认，暂不删除Pending次数限制或扩容量。

已确认gen22/gen26/gen28三个target均无进程引用/打开文件后，仅清理其Rust编译残留，释放8,227,704,832分配字节；source/output/log保留。收据 /tmp/scriptos-m1-gen22-gen26-gen28-target-cleanup.json。


### 修复 peer ACK 清除正在重读的 SYSTEM RX

只读交错核查发现实际代码中的借用竞态：SYSTEM已提交terminal但NORMAL尚未最终ACK时，SYSTEM下一次progress仍会Receive同一pending请求；HS先返回其长度，Kernel随后才从RO RX构造slice/decode。独立HS STIP可在这两步间切到NORMAL，其最终ACK原先会清零SYSTEM RX；SYSTEM恢复便可能用旧长度解码零页而InvalidDescriptor。首次请求的decode不受这个特定交错影响，因为terminal尚未形成。当前callback没有再Receive重入，不需要新增锁或lease状态。这是可成立的代码因果路径，但尚未取得该次冷启动RX字节，不能声称已证明它就是gen29/gen30错误的唯一原因。

仅删除NORMAL最终terminal ACK对SYSTEM RX的清零。SYSTEM的下一次有效Receive在其自身停止点覆盖旧RX；无pending继续返回0，quarantine沿原路径scrub；NORMAL自身RX和双方private暂存的关闭不变。原TX本就保留可见残留，保留RO RX不增加有效请求或业务权威；也不在空轮询重复清69632B、不增开关/缓存/锁/重试。协议文档明确接收者借用的结束点，Kernel同步注释；实际Native编译与主链待下一镜像。


尝试直接在aarch64 Host运行HiveBase formal_timer_测试时，现有sbi-rt依赖无Host隔离，因RISC-V a0/a1寄存器不可用而编译失败，未进入测试，不计通过。不新增Host shim；使用原RISC-V完整producer/Guest验证本次两行生产变更。


### gen31：Identity 的 Ready Start 将合法队列背压误当终止

gen31（f0070938）完整producer/原Native门通过，source_inputs_unchanged=true；raw SHA256 b673adc96390d666e475961491157b0e31e352ff7a2dfa76c73b777a403731c3。未在这一代另取无debugger完整启动计时。gen30 lean诊断首次捕获Identity ProcessExitDeclare(status14,stage6)，实际是Ready而非Memory；gen31再次捕获相同阶段。gen31实际snapshot_control_buffer的BufferArena.available==0分支断点未命中，未扩Buffer池。正常Borrow/Close释放链只读核查也未找到漏引用路径。诊断 /tmp/scriptos-m1-d140-gen202610293{0-lean-failure,1-lean-capacity}-probe/，均非完整Guest门通过。

新的gen31窄调用探针，在普通Namespace.DescribeGrant之后只跟踪同一Native frame至Invocation Close：Identity frame1301883032、sepc169981647476先DescribeGrant成功，再Snapshot72B成功（descriptor1688849927372806），随后REPORT_NODE_READY Start control281479271677960、同deadline101811817630直接返回[14,0,0,0]。因此具体失败是Start的发布前ResourceExhausted，不是Snapshot、恢复或MM Pending。资料 /tmp/scriptos-m1-d140-gen2026102931-ready-call-probe/。

M1机器NAMESPACE_ENDPOINT_QUEUE_UNITS=1，经provider intent原样成为实际queue_capacity。service-loader会用ObserveNode轮询；单个Observe占据唯一FIFO格即可让Ready Start暂时被拒。现有runtime_native::namespace::ControlClient正以Start→YieldBackpressure→Start消费该合同；共享report_node_ready_with却直接失败。仅让该helper对明确发布前ResourceExhausted保留同一Start/descriptor/deadline并yield；yield WouldBlock保持让调度状态，成功后才重发Start。其他Start/Yield失败均沿原关闭descriptor路径返回，不重发未知效果；无新次数墙、clock刷新、实体或队列扩容。

UART原公开页用例现覆盖两次队列拒绝、一次yield WouldBlock、随后成功，只快照一次，三次Start使用相同descriptor/deadline，最后Wait/Take/Close与清零成立；该模块5 passed。补充未知/期限Start与yield失败的关闭顺序用例1 passed，确认没有重发未确定调用。日志 /tmp/scriptos-m1-ready-backpressure-{tests,failure-tests}.log。新签名普通产物/审批重绑定与实际主链待下一代，当前M1及10秒均未完成。


### gen32 普通产物与实际 VFS 页偏移同步

gen32（ba23d903）14份新签名普通包通过，source_inputs_unchanged=true。原derive-service-inputs导出SYSTEM Source f06b0005bf837ca2546d88c09fc1c1f9a4f7efb764019f4b3906395ea2106daf、complete Selection d0b43054404d362aeffdd09ab9b40524e9d748f98f8de13f4706ef5d8b8e8b55；NORMAL Source 0e81f4348f8167f8ab7b0c80bb88da5371f12a958e9ab8099d86e937f87b4f98、complete Selection f6d680c1222e1ffeaf3c848c2d1347594cc8442b5d503a13ac18735ab809facf，长度仍30007/15323，原owner limits/实例顺序不变。

实际链接符号核对：VFS raw从0x75000..0x76000移至0x76000..0x77000；机器单一M1_VFS_RAW_PAGE_OFFSET同步为0x76000。Identity、Credential state/raw/identity、Environment窗口不变。精确更新四ID、同源2226B catalog与CatalogBinding object_id dc34b706939f0be4b4f8454eafbb48a9c77f70338204aaba200d06926eac07f1、commitment d186e7c58ff95fd542ed13ad7b78fd1ebe7ba71b1e3bcf32a3752e679b41969f两字段。只读复核与导出逐字节一致；当前Host producer重编译后原root-profiles比较实际通过（/tmp/scriptos-m1-d140-gen2026102932-root-profiles-check）。新完整镜像与真实主链待验证。


### Ready 统一入口同时覆盖 Terminal 与 env action 回执

全调用方复核发现Terminal.report_node_ready与Shell.ready_observation仍有同一Namespace ReportNodeReady的独立实现，Start也会把队列背压直接返回。后者实际被environment_actions_runtime通过streams别名调用，必须保留child_epoch/sequence生成env commit操作ID，不能删作无调用函数。统一让原report_node_ready_with返回已解码的ReportNodeReadyReply；原只需成功状态的六个调用方显式丢弃返回值，Terminal改为薄转发，Shell.ready_observation直接返回共享helper的原回执。不增入口/状态/静态页，净删除重复流程。

UART共用helper用例同时验证返回child_epoch=7/sequence=1及队列背压/独占快照；5 passed。未知Start/yield失败关闭用例与Credential原typed Ready调用各1 passed，共7项。日志 /tmp/scriptos-m1-unified-ready-receipt-tests-v2.log、/tmp/scriptos-m1-unified-ready-failure-tests.log、/tmp/scriptos-m1-unified-credential-ready-tests.log。gen33在普通产物阶段主动中止，尚未完成producer，不挪作最终镜像证明（/tmp/scriptos-m1-d140-gen2026102933-cancelled.json）；下一代从包含全部统一调用方的提交重新生成。


### gen34 统一 Ready 回执的实际签名输入

gen34（d4b1480c）14份普通包成功，source_inputs_unchanged=true。实际SYSTEM Source ee81d97b54551d448d0a430a92872f006b1a3910c351387ad2498722e87dbc68、Selection a7b9d084ddd3de1d677d0d5c42c81a9b0697d6464eb828dbbfe7bc0f08a46c8a；NORMAL Source 611f682022e71e4e3563fe845b900f131723eb02fd8b4ceb53845c2eaaae528e、Selection eab8d2edef5786b10773c000f651d52401d15b5b2816c082ecf2ecb2a60c196a。Source长度与owner limits仍30007/15323及原配置。VFS raw随重复流程删减移回0x75000..0x76000，机器单一偏移相应同步；其余四组链接窗口与gen32一致。

Catalog仍2226B，object_id e23726a55190465a92ae5d8003778c4b60151d526f10bf394fa16e666716290b、commitment 1acc30e83ebd88d3e4651cf375535643516826e7eb3c29e0d7d503015f08e9d8，两字段及catalog实际字节全部同步。当前Host producer在更新后重新编译，原root-profiles比较实际通过（/tmp/scriptos-m1-d140-gen2026102934-root-profiles-check；构建日志 /tmp/scriptos-m1-gen34-root-producer-build-v2.log）。停止的gen33 target无进程消费者后释放1,150,468,096分配字节，保留source/output/log与 /tmp/scriptos-m1-d140-gen2026102933-target-cleanup.json。真实主链待包含全部调用方的完整镜像。

### gen35 冷启动与驻留槽探测

gen35（4b7876a6）原完整producer/Native门通过，source_inputs_unchanged=true，raw SHA256 8fa2bd92df066f609e78daaac0a8b9a173789ed0064bd3e48c8d40db0133cdae。独立冷启动从Popen前计时，前10秒无debugger/QMP；10.005675秒仍未得到可信控制台响应，300.015秒采样确认SYSTEM停止，300.418454秒清理。未完成启动，300秒不能作为启动耗时。证据 /tmp/scriptos-m1-d140-gen2026102935-mainline-smoke/。后续窄探针已抓到NORMAL主动ProcessExit，状态22，具体原始Native帧仍在定位；不弱化D90或将残留RX等同失败请求。

120秒SYSTEM采样落在anonymous_page_owner，尚余2790个槽探测。已有匿名哈希仍被连续分配的boot页占据长前缀拖累。23539303曾将原next_boot_slot搜索提示混合分散到同一arena；当时只读核查未发现下游的物理连续性要求，gen36实测证实该判断有误，具体更正见下文。新增固定混合负载验证探测跨度，原槽重用测试曾改为验证实际发出的slot而非分配顺序。boot槽/abort、匿名resident、MemoryControl匿名、import window共69项通过，日志 /tmp/scriptos-m1-boot-slot-validation-{0,1,2,3}.log 与 /tmp/scriptos-m1-boot-slot-import-tests.log；这些Host测试不足以证明DMA连续性。

### 修复 NORMAL Source 获取被旧操作列表拒绝

gen35 双VM终止探针从NORMAL发布的原Native帧捕获ProcessExitDeclare(status22,stage13 PackageContent)，Assembler base=0xaf153000。更窄的Native fail入口捕获原caller RA=base+0x1e9e8；结合实际ELF中Reply::decode之后的0x16548..0x16558，可确定是acquire_source返回Provider(NotAuthorized=2)，并非check_source_observation或Provenance。编译器将该Result错误编码为0x200000005，不能按源码枚举顺序把寄存器5解作Provenance。证据 /tmp/scriptos-m1-d140-gen2026102935-{all-terminal-frame,native-source-failure}-probe/，均为诊断，不计完整Guest通过。

实际已严格解码的RX seq145为workspace2/role11的NORMAL Assembler、Package op6 AcquireSource、无Buffer。机器Endpoint及peer Source传输/import已有该操作；Package CallerPolicy却另列五项旧range操作，authorize在任何目录查找之前直接拒绝op6。删除这份重复操作列表，复用原Endpoint授权及Request::decode；保留完整机器workspace/role、BootRoot/issuer、direct sender等调用者身份合同。原peer用例改为接受这一合法AcquireSource，并确认非M1本地策略仍拒绝peer。package_catalog模块17项通过，日志 /tmp/scriptos-m1-package-source-policy-tests.log。新镜像主链与10秒目标仍待实测。

### Resident 控制消息只摘要 canonical 字段

BootResidentGateway原解析器先拒绝408..4096的任何非零字节，message/receipt却仍每次哈希这3688B确定零尾。当前唯一wire升级SOSBRG02/version2，message与receipt改为v2域，只摘要原128B header+280B body；无双parser、兼容模式或新增状态。物理mailbox仍4096B，原零尾拒绝顺序不变；scratch完整页和content摘要保持完整数据覆盖。规范按仓库版本规则迁为v2.1并修复引用。6项定向shared用例通过，覆盖canonical参考摘要、字段变动、已重算摘要但非零tail仍拒绝及v1 magic拒绝；测试结果 /tmp/scriptos-m1-boot-resident-gateway-v2-shared-test-result.txt。该优化尚未进入gen36，不将其计作gen36性能结果。

### gen36：恢复 Boot DMA 连续槽，改进匿名探测

gen36（1961447a）原完整producer/Native门通过，source_inputs_unchanged=true，raw SHA256 2f9c8e35178845e05e7e80c01787d1cd0aca785f3415e008479c7cfd61d32268。无debugger冷启动10.009573秒未达控制台，15.129927秒确认SYSTEM停止，15.496174秒清理；未完成启动。双VM探针捕获SYSTEM BootRootReadyFailed(status11)。实际Native gp与sepc唯一匹配Block ELF的invoke；原failure_digest匹配Block Stage6 DmaBind。证据 /tmp/scriptos-m1-d140-gen2026102936-{mainline-smoke,all-terminal-frame-probe}/，不是启动耗时或主链通过。

根因是23539303的Boot槽散布：HiveBase boot_resident_gateway以pool base+resident_slot*4096派生GPA，Block DMA依赖原顺序分配形成连续页。恢复原reserve_boot_slot与其顺序/重用断言；不放宽DMA检查。性能改为匿名自身的互素步长探测：从黄金比例候选起选择与PAGES互素的常量步长，reserve与三种lookup统一槽公式，仍可遍历整个原arena、跨删除空洞、用原probe span，无新状态或索引。固定混合负载同时验证Boot槽连续及匿名span；新增零/一容量、素数/合数与生产20480容量的全槽可达用例。匿名15项、MemoryControl51项、Boot顺序1项、import2项共69项通过，日志 /tmp/scriptos-m1-anonymous-stride-tests.log、/tmp/scriptos-m1-anonymous-stride-validation-{0,1,2}.log。新镜像待验证，未宣称性能达标。

### gen37 普通包与 v2 消息的实际输入重绑定

gen37（08cd2398）普通包阶段通过，但完整producer在root-profiles因原独立机器输入仍指向旧包而停止；未产出完整镜像，不计完整通过。原derive-service-inputs导出SYSTEM Source edad8a0abe8a39c35610f8d2d009244dc3893606e793c57cede807255bb38eb8、Selection 10e1183a1d7c1f492e237160e4d8ff50e9a6728174772d22be6b41f9a245c8ba；NORMAL Source a1c54e0c3c59e9f5a5e29ca75e77dd6d99fa168faa45b441a5bbc1bd66f292c1、Selection 6eaf0c463ff62e4ef6ee0d75886fd764fe90158606d082a8ca86d83fb2dfed25。长度30007/15323、owner limits/实例顺序不变，实际nm窗口与gen34一致（VFS仍0x75000）。

同源catalog仍2226B，object_id b086981daae5ed891a6459eb41aa46a7e326221eb233daf42e3da56b9265c01b、commitment addd4093f79c7b0db04f64c309b61851c0e2586cf63fbc40e959747ec63a4373，四ID/两摘要/实际catalog字节同步。当前Host producer重编译后，原root-profiles对gen37实际输入比较通过（/tmp/scriptos-m1-d140-gen2026102937-root-profiles-check，review.json与service-inputs同前缀）。确认无进程引用/打开文件后，仅清理gen34/35/36 target，释放8,227,401,728分配字节，source/output/log保留；收据 /tmp/scriptos-m1-gen34-gen35-gen36-target-cleanup.json。下一代完整镜像待验证。

### gen38：Source 已进入跨 VM 导入，压缩缓存逐页查找

gen38（108bd285）原完整producer/Native门通过，source_inputs_unchanged=true，raw SHA256 0927e603e424581bd95b32bc754a12a3988594efd118f0911f9abadd9675fea5。冷启动10.004705秒未达控制台；300.162166秒结束观察时仍无控制台、无进程提前退出，300.173467秒清理。这不是完整启动耗时。日志 /tmp/scriptos-m1-d140-gen2026102938-mainline-smoke/。

实际短采样已看到SYSTEM progress_peer_source_output与NORMAL Source导入，证明越过原op6拒绝。100次QMP短采样中34次落在Source逐页读取调用的ResidentPageSlot::cache_page_for；20次为NORMAL Blake3，其他分散。该额外采样在10秒目标已失败之后进行，原始数据 qmp-profile.json 与 /tmp/scriptos-m1-gen38-qmp-profile.log。Cache每次cache_page原先从0遍历整个20480槽arena；将Cache页插入和逐页查询复用匿名页原bucket/互素步长/同一个max span，仅将原字段改名runtime_probe_span。一次性完整操作的namespace/replay/vacancy预检保留，不增索引、页表、counter或池；Boot顺序不变。Cache promotion、回退、Detached、Closed、ACK均保留原slot且无DMA连续性要求。

Cache8项（含Boot前缀+匿名/Cache混用及删除洞）、匿名15项、retained ordinary Output6项通过，日志 /tmp/scriptos-m1-cache-probe-tests-v2.log、/tmp/scriptos-m1-cache-probe-validation-0.log、/tmp/scriptos-m1-cache-output-order-tests.log。原Output测试按对象page index推断D130释放顺序，现按真实ResidentPageId.slot排序，仍验证错误顺序拒绝、原页各释放一次。扩展ordinary_creator模块曾92通过/3失败：其中该顺序断言已修复并定向通过；另两项失败在lifecycle_ordinary_transfer_tests.rs的既有InvocationPolicyRegistry<1,2>装入8条IDENTITY_INVOCATION_RULES，属独立测试fixture容量债务，未改生产额度或混入本次修复。完整日志 /tmp/scriptos-m1-cache-probe-validation-1.log。新镜像主链和10秒目标仍未完成。

### gen39：实际 MM Source 导入前的预算拒绝

gen39（aa7c9626）原完整producer/Native构建门通过，source_inputs_unchanged=true，raw SHA256 c1827e86e95cc430963bcdc14b7da46fa359b5977e799606a17d1082bbb58b49。独立冷启动10.006885秒未达控制台；600.004812秒观察结束仍无控制台，600.033583秒清理，不能作为启动耗时。证据 /tmp/scriptos-m1-d140-gen2026102939-mainline-smoke/。另gen38终止探针主动SIGINT退出，期间没有终止命中，不计Guest通过。

gen39 import_peer_source入口探针300秒未命中，故不能继续把循环当成导入中持续计算。随后只跟踪NORMAL Kernel Observe及由实际Native帧gp派生的MM镜像地址（0x9f360000），在实际prepare_source_begin的quota比较PC RVA0x529c8捕获：Source=147312B，virtual_after=1532 > virtual_limit=1506；resident_after=1112 <=1502；preserve=845 <=1262。反汇编证明这一步直接跳CapacityExceeded，MM progress_peer_source将其转ResourceExhausted并吸收重试，因此尚未到Kernel Import。原始寄存器与MM_SOURCE_QUOTA在 /tmp/scriptos-m1-d140-gen2026102939-mm-source-admission-probe/gdb.log，诊断不用于启动计时。

机器Assembler原预算只包含镜像、256KiB stack、窗口和4MiB匿名arena，漏计当前peer Source缓存。按已存在的MM_SOURCE_MAX_BYTES/ROOT_PAGE_BYTES增加256页Virtual/Resident headroom，Preserve不变；同角色原统一政策变为1762/1262/1758，没有新增flag、池、计数器、期限或修改MM重试。回归用实际1496/845/1076页baseline验证147312B与原1MiB上限均可导入，定向packaging测试1通过（/tmp/scriptos-m1-source-cache-budget-tests-v2.log，需同时启用shared与consumer的原c4-memory-import feature）。先前配置只开shared feature的测试未进入执行，不计通过。新镜像待真实主链与耗时验证。

### gen40：预算修复后暴露 SYSTEM PM PermitWait 失败

gen40（69ecce07）完整 producer/Native 构建门通过，source_inputs_unchanged=true，raw SHA256 4f0966a9f9e95f47f4e23d663c88a92123b7ac26422e013fc57363ecb7bd7c50。独立冷启动前10秒无 debugger/QMP；10.007046秒仍未达到控制台。240.052805秒采样确认 SYSTEM Kernel 已停止，252.737496秒清理；没有完整启动耗时，未满足10秒目标。该次迟接诊断与另一只读探针碰撞，未取到有效 stopped-rx，不据此解码请求；独立重跑的双VM首终止探针才作为失败依据。

独立探针捕获 SYSTEM ProcessExitDeclare(status7 OperationDenied, stage5 PermitWait)，原 Native frame gp=0x9fcca800、sepc=0x9fcd2322，唯一对应 PM invoke RVA0x8302。后续 PM fail入口在 0x9fcca6ee 再次确认 a0=5/a1=7、caller=base+0x4fac；具体失败调用仍待更窄的原调用记录。证据 /tmp/scriptos-m1-d140-gen2026102940-{mainline-smoke,all-terminal-frame-probe,pm-failure-probe}/。这不是主链通过或完整启动时间。

### 复用已发布的 inventory 绑定事实

gen40 的100次短采样多次落在 current_local_workspace_provider/ready_local_workspace_provider 的 BootInventoryBindingFacts::binding_digest。runtime_local_source_identity 原来每次重新 validate_inventory_binding；source_lease、inventory_bound、blueprint 在进入 Active/Unhealthy 后没有生产写入路径，首次 record_inventory_bound 已完整验证，未发布回滚才清空。保留原 phase/generation/policy_generation、绑定和 source 存在性门，以及调用方独立 lifecycle/HandleTable 授权；仅取消运行期的重复全绑定重验，没有新增缓存、标记或索引。

runtime source role 两项、真实发布入口拒绝不匹配绑定一项、非M1/NORMAL/Unhealthy provider拒绝一项共4项通过，日志 /tmp/scriptos-m1-runtime-inventory-{tests-v2,entry-tests-v2,provider-tests}.log。原 boot_generation inventory fixture 在新增代码前即 RootPlan InvalidHandleEntry，未修生产或扩大范围；测试改用现有有效 runtime fixture，经原 record_inventory_bound 入口覆盖相同绑定拒绝。旧的发布后直接篡改私有绑定测试移到该真实入口，运行期标量门与 root role/index 反例保留。性能收益待新镜像实测，不将采样计作整体加速证明。

### gen40：原始 PM 附件预算被旧常量拒绝

窄诊断确认 NORMAL MM 的 sepc RVA0x77f8c 是 MM 对不可恢复 Kernel 错误的编译后失败分支：memcmp 返回后显式跳到该 padding/unimp；不是 PC 恢复或代码页损坏的证据。部分候选 `li a0,7` 在后续条件仍通过时也执行，已排除这类假阳性。覆盖全部正常路由的探针因断点累积明显拖慢 Guest，主动终止，不用于耗时或主链结论。

实际外层接收返回探针捕获 SYSTEM PM preflight_formal_active_provider_receive_into 的共同出口 a0=7，RA=base+0xa9dca，明确来自 IpcAuthority::prepare_bounded_receive_mode_into；下一次只跟踪 IPC 出口，s11=7、RA=base+0x1b171c，明确来自 bounded_request_attachments_for_receive。最终 prepare_release_ordinary_start_permit_request_attachments 返回 Err(-2,7)，provider 原表已保留。证据 /tmp/scriptos-m1-d140-gen2026102940-{receive-result,ipc-receive-result,custody-result}-probe/，及 /tmp/scriptos-m1-gen40-custody-provider-table.bin。

交付 ELF 的字段偏移解码原表：Invocation(0,2530,Invocation)恰好7份已发布 Move，含规范零权限 StartPermit、Namespace 和5份 Endpoint extras；source槽均不同，deadline/epoch一致、depth0、Owned/Movable。其中 provider slot7 的 Endpoint object(5,1) operation_budget=16，其余 extras=1。机械 custody 却仍要求每个 extra 的预算恰好1。CoreInitialPlan/InitialHandleSpec 已支持任意正预算，生产 Start 门按 spec.operation_budget 收窄，LA在目标 staging 和失败清理时也逐项比较原计划；接收层这份旧常量会拒绝已经合法排队的启动。

只将 extras 的预算条件从 !=1 改为 ==0，Namespace 原预算1与 StartPermit 原全零合同不变；不新增实体、缓存或旁路，原 LA 精确计划比较保留。实际16预算的 custody 保持、原引用清理和零预算拒绝回归1项，以及原 custody 精确Move、错slot/generation、混合/非Move3项通过，日志 /tmp/scriptos-m1-nonunit-initial-budget-test.log 与 /tmp/scriptos-m1-start-custody-validation.log。该修复尚待新完整镜像验证，未宣称 NORMAL MM 的独立失败已解决或10秒达标。

gen37/gen38闲置 target 清理前已检查进程与打开文件，释放4,926,124,032分配字节；仅删除编译残留，source/output/log及gen39/gen40保留。收据 /tmp/scriptos-m1-gen37-gen38-target-cleanup.json。

### gen41：SYSTEM 越过预算16拒绝，仍未完成主链

gen41（8363af8d）完整 producer/原 Native 构建门通过，source_inputs_unchanged=true；raw SHA256 4e8d44d5d36fa8aede0e2f20c381175a9b5374252bfd33467c4bbe02a68cc1ad。独立冷启动前10秒无debugger/QMP，10.008458秒仍无可操作控制台。后续100次短QMP采样中52次为NORMAL固定PC base+0x566，交付ELF确认是formal trap-fail最终WFI；原sepc为Native MM base+0x77f8c/scause2，与前述MM不可恢复错误分支吻合。确认终止后主动回收Guest，354.982531秒记录观察结束、354.982656秒清理；没有完整启动耗时，10秒和主链仍未达标。日志 /tmp/scriptos-m1-d140-gen2026102941-mainline-smoke/，该观察时长不是启动时间。

独立最早终止探针已捕获SYSTEM Assembler ProcessExitDeclare(status22,stage14 Assembly)，Native base0xb4285000、sepc=base+0xccf0、RA=base+0x18576；具体原始Assembly错误仍在定位，未将其泛称为Lifecycle阶段。证据 /tmp/scriptos-m1-d140-gen2026102941-ipc-receive-result-probe/。此前PM的预算16拒绝已放行，但不能据此宣称NORMAL MM的独立失败也已修复。

只读交叉核查确认预算16确为Credential slot6的Entropy/Random client机器配置（boot_native_source.rs的ENTROPY_RANDOM_MAX_OPERATION_UNITS）；共享层已有credential_entropy16_endpoint_move_fits_pm_descriptor_and_keeps_full_budget编码用例，缺失的是Kernel custody接收覆盖。本次修复保留lifecycle_ordinary_start_ipc的Start Move、目标staging与reserved-failure清理中按CoreInitialPlan.spec.operation_budget的精确比较。

### gen41：缩小首故障探针，并移除运行期 MemoryControl 重复摘要

独立 Native 最小断点探针先命中 NORMAL MM 的实际失败指令 base+0x77f8c，未先命中 SYSTEM Assembler 的取消入口。MM 的 Receive ecall 是 base+0x5ce56，栈内原 control=0x20300000000，s2=0x700000000，确认该 Receive 返回规范 OperationDenied；不能把稍后的 Assembler 取消64次耗尽 Pending 当作起因。日志 /tmp/scriptos-m1-d140-gen2026102941-minimal-stop-probe/gdb.log。其他独立布局探针记录 SYSTEM 前4次 prepare/complete 成功和4次 OrdinaryPrepared。Rust未repr枚举在该交付ELF中有优化布局：Ordinary/OrdinaryPrepared/Failed 的原生tag分别为9/10/11，不能按源码序号解码；按旧推断拦到的tag9不是业务失败，已排除。

另一次限时诊断在 SYSTEM Kernel Hasher::update 截获 RA=base+0x1880aa，精确落在 boot_mm_memory_control_digest 内的4字节update。validate_active_memory_control 原先先比较完整 ActiveMemoryControlFact（派生PartialEq，覆盖所有字段），又重新哈希同一事实。Ready事务已计算并原子保存事实与摘要；生产后续没有修改两者，只有未发布清理清空。去掉该运行门的重复哈希一行，保留 Active generation/policy generation、完整事实相等和摘要非零；首次发布与显式一致性检查继续使用原摘要函数，没有新增缓存或状态。性能收益仍待新完整镜像实测。

MemoryControl真实D90错事实/错阶段与原撤销重放2项通过，日志 /tmp/scriptos-m1-mm-control-d90-tests.log。现有 ordinary_system_policy_uses_real_ready_mm_and_actual_pm_d90_barrier、production_mm_ready_activates_root_pinned_memory_control 两个完整fixture分别在 boot_generation.rs:18807、18417 的 begin_production_generation_and_bind 就 InvalidDescriptor，发生于 MM Ready/本次运行门之前；未修改fixture或生产边界，日志 /tmp/scriptos-m1-mm-control-rebind-test.log、/tmp/scriptos-m1-mm-control-existing-test.log。

### NORMAL Assembler 的第4个窗口被旧总数门误拒绝

gen41 最小返回探针捕获 NORMAL return_formal_reply 的实际结果[7,0,0,0]（/tmp/scriptos-m1-d140-gen2026102941-mm-denied-probe/）。返回前分支 RA=base+0x194fea，确定 preflight_formal_active_provider_receive_into 已返回错误；共同出口进一步捕获 RA=base+0xa92b2，交付ELF对应 validate_formal_active_provider_received_invocation 返回。证据 /tmp/scriptos-m1-d140-gen2026102941-mm-receive-{error-branch,outer-result}-probe/。outer原栈保存了 ReceivedInvocationEnvelope：NORMAL Assembler (process3/gen1,role11,workspace2)，operation4 AcquireBulkBufferWindow，inline=[54,3]，即普通输入窗口profile3；原栈 /tmp/scriptos-m1-gen41-normal-receive-outer-stack.bin。

该请求的调用方门 active_bulk_window_owner_runtime_facts_for_profile 虽已按本地SYSTEM/NORMAL选取Assembler root ordinal，仍要求整个root.bulk_buffer_window_count==3。真实producer assembler_root.rs:257-278给SYSTEM生成Catalog/Raw/ordinary共3个窗口；NORMAL另加Terminal，共4个。现有MemoryControl validate_bulk_provider已经接受本地两种合同、逐项核对profile，并通过sealed.policy_set_digest比较原批准profile、原mapping和Endpoint；ledger额外的总数3既重复又会拒绝合法NORMAL。仅移除这一行，保留Ready、本地身份、exact root/role/entry/profile key和非零sealed policy摘要；未新增if/计数缓存/开关/超时或改机器产物。

同一已有fixture加入真实SYSTEM(3窗口)/NORMAL(4窗口)后，修复前确实OperationDenied（/tmp/scriptos-m1-normal-ordinary-window-before-fix.log），移除旧总数条件后4项owner/profile/Ready/Audit/generation反例通过（/tmp/scriptos-m1-local-ordinary-window-tests.log）。旧测试中伪造任意窗口总数但保留非零摘要的拒绝断言已删除；具体profile由原MemoryControl绑定门验证。其既有MM provider测试新增真实NORMAL四窗口成功路径，原错误root混搭/角色/入口/profile/route反例全部保留并通过1项（/tmp/scriptos-m1-local-ordinary-window-provider-test.log）。尚待新完整Guest验证及无debugger冷启动计时。
