# PM Receive Endpoint 命名域误拒修复

2026-10-19，基底 `00bafb036bb007a9fa4cb7d663479c932198e71e`，有限子项 `ORDINARY-PM-RECEIVE-ENDPOINT-DOMAIN-01`。属于既有 F2 / 2.1y.3a；完成状态由独立 review 对冻结候选精确 CAS 登记。

## 根因与修改

原 v8 Guest 的 PM Receive 成功返回 canonical 200B 信封，Endpoint ObjectRef 为 0/1/epoch1，而 PM 的 provider-local 句柄为 10/1。Shared decoder 将这两个命名域作数值比较，第一门返回 WrongEndpoint。实际 PM 关闭收到的 Permit，ReplyCommit 返回 InvalidRequest2；Assembler TakeResult48 的 transport/provider/delivery 均成功、业务状态为 2，随后 Exit7/Stage15。原 844 events/347 pairs、FAIL/GDB1/QEMU0、无 timeout、输入与714源稳定均保留。

`kernel_abi` 明确该字段是 ObjectRef；真实 Kernel Receive 已绑定 exact endpoint/route/epoch，D066/D125 禁止从本地启动槽补齐身份。本片删除 decoder 的 local endpoint 参数、跨域比较和 WrongEndpoint variant，PM 原 Receive target 保持本地句柄；C4 caller 删除将 ObjectRef 数字伪装成 RawHandle 的自比较。保原 Kernel allows/route/identity/table/revalidate、请求形状、直接批准 Assembler 身份及 typed StartPermit 门，无新 helper、映射表、ABI、grant 或预算。

原 genuine Move/Receive helper 在 Receive commit 和实际 PM table proof 后，增加 exact ObjectRef 与本地句柄不同且 PM decoder 接受同一 Permit 的检查。714源仅 Shared、PM binary、C4 caller、该 fixture 四差异；产品和测试共17增/17删。红绿 fixture 只适配删除的参数，保持原机制和 oracle。

## 实际验证

| 门 | 结果 |
|---|---|
| 原 genuine SourceCaller exact fixture | 旧 API 真实 WrongEndpoint，修复后1通过；同原 Move/Receive commit/table proof |
| Shared lib 全 features / PM binary | 530 / 27 通过，均0 filtered |
| Kernel default / formal-m1 完整 lib | 1194通过+4原 ignored / 1583通过+5原 ignored，0 filtered；formal 原全 Counter 精等 |
| fresh 原 producer / Native13 | 20步、15 executions 全成功；185公开输入、139输出复核，3 opaque仅 stat；13深度与上一片相等 |
| 双 Kernel 原完整 linked block | 每侧54 runtime+bootstrap+restore，max248432≤507904，bootstrap64224/64064≤65536，restore0 |
| fresh SourceCaller 完整 lib | 1609通过、5原 ignored、0 filtered，原1614完整 Counter 精等；22公开输入、2 opaque stat及714源稳定 |
| 原 strict SYSTEM9 | 21 events、九个 canonical Ready 对/digest、同frame/sepc/PC+4、restore/finish；observer精等原版，GDB/QEMU0，无timeout |

最初 red-v1 误用 formal-m1 选择了0个目标测试；wrapper拒绝，完整保留日志/实际 binary/.d，并单列 runner selection error，不计 OS 红绿。该 fixture 原 cfg 是 source-caller-host；后继 red-v2/green-v1 使用上一片真实 producer 的原 manifest/Source，新完整 SourceCaller 则消费本片 fresh producer。只有原 Rust 测试内部消费 Source，agent wrapper 仅 stat。

16个 ELF 均与上一片保存产物比较：双 Kernel `.text` 各-92B、`.rodata` 各+8B；双 PM `.text` 各-20B。双 Assembler `.text` 尺寸相等但内容变化、`.rodata` 各-8B；双 MM 和 SYSTEM Package 的所列 text/rodata 尺寸相等但内容变化。Boot `.text` +84B、rodata 尺寸相等但内容变化。NOBITS 只核尺寸，未增加；不把静态门当运行峰值。原 checker、sort proof 和预算未改。

## 同 v8 Guest 新边界

observer 与红态逐字节相同；原 verifier 的 provenance、opaque copy、600秒和 cleanup 不变。新执行保留原诊断 FAIL/GDB1/QEMU0、无 timeout，849 events / 351 calls / 350同frame/sepc/PC+4 pairs。唯一 pending 是 PM Reply348，已抢占至 Assembler，不能当作 observer 或 OS 失败。

- 339 PM Receive 同为合法 ObjectRef0/1 与本地10/1不同的200B信封，直接 Assembler 身份和唯一 StartPermit 保持。
- 342 同 received Permit 的 AcquireTargetProcess 成功；343 取得的 Process Observe 成功；344 同 Permit StartCommit 返回 `[0,1,10,10]`，公开 outcome 为 Started1。
- 345 同 Process Observe 解码为 ExitPending，pending AddressSpace|Backing、exit1、seq0；346 Permit Close 成功。347 对同 Process/exact exit1/expected seq0 的 Progress 返回 Reclaiming，pending仍为 AddressSpace|Backing、seq1，只证明一次 active D130 前进，未观察 backing Release、ACK 或 Completion。348 同 Reply 请求 provider0/业务0，未等其 frame 恢复即切至调用方。
- 349 原 Assembler Invocation TakeResult48 的最终 revision1 header，transport/provider/delivery均0，inline `[0,0]` 为 Started；350 Invocation Close、351 LA Close成功。两个公开 header 均在原4/body/4三段成功且最终 revision/Native Success 后采集，观察字节204/52不混作编码长度。
- 原停点为 `first_LA_Close_after_MC_PhysicalClosed_diagnostic_only`。这是诊断边界，不是 D90 全部物理释放或普通运行验收。

中间还观测到 `formal_handle_dynamic_terminal` 的新 frame、scause2/非法指令；当前 overlay 没有将该 frame 与 exact ordinary 身份、实际 ELF、StartupData/argv 联合。下一片先完成此定位，不能仅凭源码 argc0/consumer argc1 差异断言实际原因。业务 Ready、argv 输入合同、父第7/8、DYNAMIC/Device/Unhealthy、Assembler持久consume→typedClose及完整 F2/M1 继续开放。

冻结证据位于本地 `target/evidence/m1-20261019/ordinary-pm-receive-endpoint-domain-v1/final-candidate-v2/index.json`，包括四源/两 root 文档、四 registration after、全部公开产物与 opaque stat、红绿/完整矩阵/原失败和新 Guest disposition。v1因补充上述 typed reclaim 边界而由v2取代，原索引保留；714源及全部实际执行证据未改。每个 finite child 正常 commit/push，随后只清本片已结束 owned Cargo caches，保实际产物、人类 stash 和同步备份。
