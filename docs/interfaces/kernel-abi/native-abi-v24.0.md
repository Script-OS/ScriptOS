# ScriptOS Native kernel ABI v24.0

本版在同一 `Process::CoordinateReclaim` facet 增加完整 Completion 读取和 exact ACK。`KernelABIRevision=24`；ELF、manifest、Requirement、SDK、formal route 和 PM 同时硬切，不保留旧 major decoder。未变条款继承 [v23.0](native-abi-v23.0.md)：Observe3、Progress4、counter、active cohort 与物理屏障均保持。Native ABI ID v2、Startup2、Requirement v4 framing/domain、SystemMemory6、MemoryControl8、MM Entry5 不变；Requirement 全文使用 `kernel-abi=24`，产生新的完整 digest。ProcessSelf known rights 仍为 `0x3`，canonical PM Coord 独立为 `0x4`。

## 同一个 Process 入口

| 操作 | OperationId | inline count | inline words |
| --- | --- | --- | --- |
| ReadCompletion | 5 | 2 | `[exact_exit_nonzero, output_local_va_nonzero]` |
| AcknowledgeCompletion | 6 | 1 | `[exact_exit_nonzero, 0]` |

两者均 Blocking、attachments0、descriptor INVALID，沿原非零 epoch Boot clock attempt deadline。先核 shape、实际 sealed/current PM 完整 Process/Thread/frame/stack/SATP、原表 nonborrowed canonical Coord grant、clock/deadline、exact 当前 HTable。terminal-only PM 返回 `ProcessExiting`，只能走自身 ExitDeclare；拒绝不允许 ACK/Close 目标。

Read 要求该 grant 指向的原同 workspace、非 Root SYSTEM 完整 bound Completion，核 exact exit；原 closure 已允许 AS/MC 合法退休，不重建旧 lease。ACK 的 retained-history 成功走相同联合门，再调用原 Life exact ACK。两处生产 grant 来源仍只有原 C4 Acquire 与 D90 Discover；generic duplicate/transfer/close 不铸 Coord facet。

## 完整读取

输出复用 Shared `SOSCOMP1` revision1 的完整1280B CompletionRecord codec，包含 termination、finalized、HandleTable/AS closure 及存在时的 IPC/Device closure。成功三字固定为 `[1280, kernel_process_slot_u32, kernel_process_generation]`；generation 是1..RawHandle::GENERATION_MASK。SDK 必须完整 decode、核 record identity 精等于回显、exit 等于请求、termination epoch 等于 Acquire/Discover 已保存的原 epoch。

PM-local RawHandle 与 Kernel ObjectRef 是不同身份，不能从数据中的 slot/generation 铸造或推算本地 capability。回显和字节的匹配不替代 Kernel 对实际 capability 的授权。

固定 typed `prepare_current_completion_record_write` 只复用 private bounded range proof，按1280B/Write 校验当前真实映射、PTE、权限、process/thread/AS/epoch/SATP，最多跨两页。普通 ProcessSelf/IPC 的480B和 Audit 的656B入口不变。完成授权、完整 encode 和 range 验证后，先使8字节 magic无效，再写 body，最后发布 magic；任一 copy 失败不返回 canonical success、不ACK、不改变原事实/counter。残留完整字节不能代替成功结果。

## ACK 与有界历史覆盖

成功 transport 的三字结果只有：

| words | 含义 |
| --- | --- |
| `[0, 0, 0]` | `Acknowledged`：原 Life exact ACK 成功，包括原 tombstone 保留期间的幂等重试 |
| `[1, strictly_newer_generation, 0]` | `HistoryReplaced`：原 canonical grant 所指槽已有严格更高代的真实 bound Completion；只读 stale 分类，无 ACK 效果 |

第二种结果的 generation 必须严格大于 PM 已接受旧完整 record 的 generation，且不超过 GENERATION_MASK；旧 generation 为 MAX 时不可能产生此分类。未知 tag、保留 word、高位、相等/更小/越界 generation 均为 NonCanonical。普通 StaleHandle 不能当成功。

原 Life 单槽 tombstone/ACK 语义不变：ACK 开放 allocator 复用，旧完整 Completion 和 exact ACK 可跨新 occupant 保留；只有下一份 Completion 覆盖后旧 Life pair 才 stale。Native 的第二种结果不验证已被覆盖的旧 exit，不宣称 ACK 旧或新 occupant，也不授予 absence/Close/释放权。它只在每次实际 current/grant/clock/HTable 前缀通过，并独立找到 actual bound newer Completion 时成立；不能 catch 任意 stale 代替该证明。retained record 的错误 exit 仍拒绝且零效果。

PM 只能在已有完整旧 journal、保留同一 local capability/exit、确处 ACK pending 时接受 HistoryReplaced。它标记旧历史已替换，仍保留旧完整事实和 capability，不能记为机械 ACK success，不能修改新 Completion 或 counter。

## PM custody

原32项 target cache 和单 selected cursor 保持唯一。每行扩展完整1280B canonical bytes、checked 单调非零序号和 ACK outcome；先把全部 bytes 写入该行，再发布 accepted marker，后继 turn 才能构造 ACK。40KiB bank 在原 serve 栈最终位置逐行初始化；未接受行不形成 initialized-body 引用，不按值构造、复制或移动整 bank，不增加 heap/global journal。双 PM 原64KiB预算和 profile容量保持。

Read 短借原 static Receive storage 的1280B物理窗口；Endpoint Receive 仍传原逻辑 envelope limit。首次 Read 保存 VA 和本地 storage address。unknown/noncanonical 只重试 exact call/Yield，canonical attempt expiry 可刷新同一 target/exit 的 deadline，但已占用 Read 窗口直到完整接受都不能交给 Receive/其他业务。Host 的唯一 output 参数同时供 copy seam 和 SDK decoder 使用；生产固定原 uaccess，不将 Host copy 当硬件验收。

已 journaled 行不再 Observe/Progress、不被 Discover 覆盖。最后一个可用行接受完整记录后立即 Full，不为该最后记录发 ACK；序号耗尽则不接受新行、不ACK。两者走原 PM fatal→自身 ProcessExitDeclare→Unhealthy；不等第33个目标，不扩大实际 HTable。实际 profile 可先出现原 HandleTableFull，此时无新 grant/无ACK；该背压不等于32行日志满。

本片保留全部事实和 capabilities，未接 Assembler persistent consume/确认和其后的 typed Close/日志回收。PM RAM custody 不跨 PM 死亡持久恢复；PM 死亡结束本 generation，无同代热接管。active Device、provider publication、caller/owner-client/bulk、完整 Unhealthy 资源尾、父项、Guest/M1仍分别未完成。

## Ordinary launch 的显式 argv 输入

`ORDINARY-LAUNCH-ARGV-INPUT-01` 在原 SystemMemory6 Endpoint 上硬切 userspace ordinary Header rev2；Kernel major24、StartupData2、MemoryControl8、原 op9/Start/D90 shape 保持。调用方为每次 `begin_launch(reference, arguments, end)` 显式给出完整参数序列，包括是否提供 argv0；Runtime 不从 Action、EntryContract、显示名或 Root 参数隐式生成参数。按实际独立 checker 选出的 NoEnvironment EntryContract 编码一次，原 RuntimeLaunch 保留唯一 immutable canonical bytes 到原终局退休。

StartupData2 的总长仍为128..65536B、参数至多256项、每项至多4096B，UTF-8/text、空参数和保留字段沿原 decoder。ordinary 只接收 NoEnvironment、无 display、无 BootRoot provisioning；参数不授予身份、capability、Namespace、LA 或资源权限。M1 bootstrap 的唯一选定 action 由机器输入显式配置参数，Root 再显式交给该次 launch。此窄入口要求独立 M1 SYSTEM 编译 profile、actual ELF readonly metadata 与 typed provisioning 的 Source 精等且 Source 存在；C4、NORMAL、SYSTEM sourceNone 保持 argc0。Root 自身 argv 与 provisioning 合计仍限原4096B一页。

Header rev2 为264B：前11个u64中 word10/offset80 为 `startup_bytes`；原144B target 保持88..232；232..264 为完整 canonical StartupData 的 `package_manifest::object_hash`，使用既有 object-hash domain、u64LE总长和全部字节。这个摘要只固定本 operation 的输入，不能代替独立 contract 或授权。旧 rev1/232B 拒绝；同 Header Snapshot、LA、end、target、所有长度和摘要必须保持一致。

原 phase1..7 含义保持，新增 `StartupChunk=8`；实际顺序为 Header→Catalog→Record→Source→Package→Startup→SourceMove→Finalize。第五段沿原 exact Header Borrow、两页 ReadBorrowed bulk、request id/cursor/重放/Source custody 交付。各 chunk 的 target offset 与 provider window offset 分别处理，每次 provider window 从 byte0 读取。MM 原 operation 的第五个 Vec 在接收前 reserve 并冻结，收齐后及后继完整检查阶段都从同一保留字节核长度、摘要、全 parser 和实际 contract。错误内容不能进入 creator Begin/Window/映射；原 Validate 若已创建 Reserved key，仍须原 Query/Cancel 和 Source 清理。

StartupData 使用一个独立 OutputRO mapping slot，页数为 ceil(total/4096)。原16个 layout slots、最多14个 image windows及独立 Stack 保持；StartupData 的实际页数进入原 resident demand 检查。placement、hash、Fill、PreparePage 和 SealOutput 覆盖全部页，尾部零填充，复用唯一4KiB staging；映射摘要绑定完整 padded mapping 长度。SealLayout 交付 canonical 实际字节数，Kernel 沿原 fully mapped、sealed RO+NX mapping 范围及逐页 retained RP/VM 门，发布 a0=VA、a1=实际总长、a2=2；Kernel 不解析或读取 argv payload。

Invocation policy 的 byte12 允许八个 exact phases，byte13..15 仍reserved0，每条304B。完整 MM set 为原13条+八phase+Query/Cancel=23条，每组 schema ceiling 精确23，24条拒绝；最大规则payload6992B。Kernel 原16 sets/256 pooled rules、aggregate admission、owner页/handle/heap/stack及调用/时间/费用预算保持，不能把 per-set ceiling 乘以sets扩大物理池。当前机器签名输入与完整 source/proof gates 必须重新闭合，旧产物、历史 observer 或 Host seam 不代替本代 Native/Guest 证据。
