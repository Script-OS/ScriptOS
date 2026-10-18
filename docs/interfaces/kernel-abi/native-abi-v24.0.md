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
