# ScriptOS Native kernel ABI v17.1

`KernelABIRevision=17`。ELF requirement、装配、StartPrepare/Commit 和 trap dispatch
必须 exact 17；不解码旧 major，不协商或回退。其余 wire 条款继承
[v16.0](native-abi-v16.0.md)。继承格式不允许运行 ABI16 executable。

## Source 引用

核心对象 tag `21=Source`。`22..31` 继续为 unknown。Source 绑定原完整
ContentBinding、seal generation 与原 cache/backing owner，使用原 generational
ObjectAuthority；RawHandle 和观察 bytes 都不能重建引用。

rights `1=Read` 表示持有不可变源对象的读取上限，不授权 writable mapping。
范围和最大权限由原 ContentBinding 与实际 consumer 联合核验。对象 intrinsic `ReadObservation=1` 读取原200B metadata；
生产者使用 [Package catalog v3](../service-protocols/package-catalog-v3.0.md) 的 AcquireSource；consumer 使用原 MM 协议。

ReadObservation 固定 Blocking、inline2 `(local_va, 200)`、finite deadline、无
descriptor/attachment。实际持有者须有当前 READ grant，其 budget ceiling 覆盖完整
ContentBinding 的 page_count；该检查不消耗 budget。exact generation、当前 grant
deadline/clock/revocation、Sealed 且 live references 全部通过后，由当前 Running
Thread/AS/SATP 的 bounded writable permit 同步 copyout 原 Observation。成功
a1/a2/a3 为 `(200,0,0)`；调用 deadline 在当前时间达到时失效，grant ceiling
继续沿原 inclusive 边界。失败可能已写入用户缓冲前缀，调用方须丢弃整个输出。
任何结果均不增加或消费 Source 引用、keeper、residency 或费用。Observation bytes
只作完整 binding 比较，不成为 Source authority；此操作不读取 sealed payload。

## Source 内容读取

`ReadContent=2` 固定 Blocking、inline2 `(local_va, range)`、finite deadline，
无 descriptor/attachment。`range` 高32位为完整对象内的 byte_offset，低32位为
byte_length。byte_length 为1..480，offset+length必须在原ContentBinding内且
不跨4KiB页；用户地址加法溢出拒绝。当前 Source 创建界小于u32范围，范围编码
不扩宽该界。当前 holder、exact generation、READ grant/page_count ceiling、
clock/deadline/revocation、Sealed/live refs与ReadObservation相同，检查不消耗budget。

原HS CacheResident journal重验同一Sealed operation/实际page/lease并经私有
[WorkspaceMemoryGateway v8.1](workspace-memory-gateway-v8.1.md)返回整页scratch。
VS只在完整authenticated reply及实际scratch digest通过后，以当前Running
Thread/AS/SATP bounded writable permit同步copyout所选范围。成功a1/a2/a3为
`(byte_length,0,0)`。共享scratch与kernel work page在所有返回前清零；无法清零
则fail-stop。任何失败都要求调用方丢弃全部输出，不能把前缀作为成功结果。

此操作不建立映射，不创建/消费Source或keeper引用，不修改cache/virtual custody、
hash、MM journal或费用。Read只观察同一immutable对象；unknown read可使用仍live的
原引用重试，但不证明physical Close/ACK。完整MM admission仍独立核实际assembler/
Reply/LA/full-input checker和Source custody，不从bytes或Observation铸造authority。

Restrict/Duplicate 和 IPC Move/Delegate/Borrow 复用原 HandleTable 事务及当前对象
状态。Closing 拒绝新使用、retain 与 transfer；已有引用仍按原 slot/generation
释放。IPC result 仍只允许唯一 owned reference，Borrow result 禁止，Query 不重铸。
generic Close 仅消费一个引用，不取消 AS、不签 physical closure、不返还 HS 费用。

Source 的 exact Move attachment 将 rights/deadline/budget/depth 全部固定为零，
作为继承当前真实 grant 的 wire 标记；非零 bounds 拒绝。原唯一 owned reference
从 Occupied 进入同 Invocation 的 Escrowed/Reserved，准备后按 exact capability、
slot/generation 和原 reservation 重验证，abort 恢复原 generation，commit 后在
TakeResult 才可见。其他对象的 Move 继续按原 requested bounds 收窄。

初始发布先预检原 SourceReserved slot，HS Seal 成功后在同一 gate 不可失败地
采用同一 slot/generation，不增加第二份 initial reference。原 Source 内另持
实际 Package cache keeper 引用，keeper 死亡只消费该引用一次。所有借用和 table
引用排空后，原 physical owner 才能 Close/ACK、scrub 与退休 Source。

MM fatal freeze 的未发布 coverage 与普通 capability staging 分离。generation
收尾在实际 IPC/D130 之后仅关闭冻结表的 Source 引用；Process/control/import
继续留到 Source 实际 physical terminal。源对象的未知 Prepare/Seal/Close 保持
原 reservation、custody 和费用，不从超时或观察结果推断完成。

本修订随 OpenSpec `c5-native-application-launch` 2.1y.3a 的生产者、consumer 和
回收联合实现推进。该 change 的 Host/Native/真实 Guest 联合验收仍开放，本文不
代表当前候选已经完成 factory 或 ordinary Begin/Query/Cancel。
