# A3 2.3d.12：Raw Block Start 阶段与有限恢复

## 修复

原 Native62 的公开失败样本在 source retention Ref CAS 的 Block Write Start 得到规范 WouldBlock `[10,0,0,0]`，随后 descriptor Close 成功，没有 Invocation。旧 helper 将 Start 与 Take/transport/delivery 错误合并，Write 因此直接进入 Fatal。

现有 RawStore caller 保留实际 Start 阶段：只有实际 kernel Start 的规范拒绝且原 snapshot Close 成功才产生 `StartRefused`。snapshot/构造、非规范成功、已启动的 Wait/Take/transport/delivery 与清理错误仍为原不确定错误。Read/Write/Flush 的 `StartRefused(WouldBlock)` 和 provider QueueExhausted 共用原四次 attempt、至多三次 Yield、同一次 absolute deadline/epoch 与原 2048 累计 work。没有重发整次 Raw CAS，也没有扩额度。

耗尽沿原 effect 边界：Read/首个 Write 可知 ResourceExhausted；已有 Write 或 Flush 为 Fatal。pre-Ready 与 DescribeNamespace 的原错误策略保持。host 覆盖混合拒绝、第四次成功/耗尽、预算 0/1/3/8、无第五次或尾 Yield、post-Start Write/Flush 不重试及其它 Start 错误立即退出。

## 当前实物验收

同一 **Source646** canonical map SHA256 `5d63b25aec807abf84616474f4f6f8aef49c74f311b11fc668dd8c6cd67e86d0` 下，完整 system-services **391/0/0**；最小 `m1-boot,package-verification` 的 C5 七项 **7/0/0**。Source646 同时包含待独立提交的 C5 writer；这些是原实物输入事实，不能称作任一中间 Git commit 的全树复验。

Native63 producer 在原 Audit whole-lib sort fingerprint 拒绝，RC1、无 completed/Guest 的原失败保留。双方重新核模块/cfg 与原输入数量、2048 元素上限、656-byte 元素、u64 key、quicksort23/pivot3 算法界；仅更新已审计闭包指纹，未放宽排序或栈预算。旧 guard 因更早 Shared/Package 闭包已拒绝而仅匹配 Audit 诊断的断言失败 **9/1** 保留；新断言接受两种原拒绝诊断，**10/0** 通过。

fresh Native64 producer **RC0 / 181.307 秒**，原 **20 calls / 17 ELF bindings**、Native13、两侧 kernel51/bootstrap/restore-prefix、16 项负门及 HS13 通过；实际 RawStore ELF **613920 bytes / ddc5250d367dbbd2e0e962bf76a0ac6952d8c5e0d87890ff4154b5d6889cb27d**。本轮拥有的两个 producer cargo target 各约 1.65 GB 已在完整编译保全、Root/独立 reviewer 对读后清理，保留工件字节与 SHA 未变。

新增补观察器沿已存在的公开 paired callback 增加一个最多九组的 Write/Flush refusal window；没有新增 breakpoint 或寄存器、私有 descriptor/memory 读取。原 OBSERVER literal、helper/main/reducer AST、九 Ready/post-nine 门及 1800 秒预算保持。旧 derivation-v1 的 `/tmp` 路径错误 RC1 保留；修正仅在 fresh v2 派生，未重跑原工具。

实际 cold **outer RC0 / 822.8566099579912 秒**，**inner GDB0 / 821.52428125 秒**，未超时、输入稳定、原 **9 canonical Ready / 21 events** 和同 frame PC+4 均通过。当前公开样本顺序为：

1. Block **Write op2** Start 返回 `[10,0,0,0]`；无 Invocation。
2. exact 旧 descriptor Buffer MetaClose 返回 `[0,0,0,0]`。
3. 同 a0..a5（endpoint/control、absolute ticks **106509515660**、epoch **1**、inline words **0/8**），新 a6 descriptor 的第二次 Start 返回 `[0,844448703447049,0,0]`。
4. exact 新 descriptor MetaClose 成功；同 deadline/epoch 的后续 **Flush op3** Start 也成功；最终 Role11 Ready。

原 retained Shared SDK 经原已绑定 rustc 直接解码公开成功 words：Write retry 为 **Invocation slot9 / generation1417**，Flush 为 **Invocation slot8 / generation1553**，零尾。decoder receipt **18373 bytes / 15e9983e96d69590ff53a69fa019e108753c44d874350a17c9d7d523b7724898**，原 32 retained 与所有输入完整对读、前后稳定，没有新 Cargo cache。

独立 reviewer 完整复读 **761 bound files / 292428119 bytes**，确认 actual observer/verifier、Source646、exact12 停止输出和公开样本；receipt **4403 bytes / 61f50a6fadf9f2f3d3a6a245cfa89befc470075e078db1d376b57decaa14eabe**。公开 Write window **3962 bytes / 3256efa5e322c99cd7aeb56f731333267bfe109409e14f551637cc75915a031b**。

## 保全与验收范围

Root terminal reader **49156 bytes / 54917af8078e4b7edfbcc3e682860e106b813ce2c4ed903049387df4b0b43269** 一次 RC0，receipt **297383 bytes / fc73ec8fd7bdc4742ece74e933513439f99a1b446dc8cf39d69ec029c8b79d54**。完整复读 786 distinct bound inputs / 224797664 bytes，另核 exact12 停止输出的完整 opaque hashes、五个 sidecars、原 reducer、公开 syscall+BootCtx 配对及四个官方 Invocation。SDK 是停止后的独立 readback，不是历史 Guest 输入；原 outer request 未改。

不可变 metadata 归档位于 `/Users/lordcasser/workspace/scriptos-evidence/a3-raw-block-start-20261011-v1`：`metadata.tar.gz` **226953 bytes / f2f84728cfdb1d59062f161de67129f7a00530b6958e44f2da5bcb389f201359**；`manifest.json` **10511 bytes / 65a876e1d6f2e59753713f45824be66f9e8365f1218196466bca5e37a8d324a3**。28 members / 2182452 metadata bytes 逐项核原路径字节、SHA、mode、gzip CRC/EOF 与 tar 零尾。只归档原日志、request/receipt、public sidecars；host/Native 资源 metadata 引用已完整保全的 C5 base 归档。source/tool/raw/ELF 身体不镜像，原处保留完整事实。

独立最终 terminal/SDK/归档 gate 完整复读同 786 输入、exact12 输出、五 sidecars、39 SDK 输入/32 retained 和 28 metadata members 通过；receipt **2770 bytes / 32ed5aac0509d03b3126eb3bd9e26ad5cc5ff78cae721de112361a203ea5a2a9**。Root 独立归档 reader receipt **730 bytes / 35164b037b2494e2f41bdc25f4c0e42da1e1a9dc1ab1fea78b9a6a67cf56aab3**；原 Guest/compiler/SDK/reader 均未重跑。

只关闭 2.3d.12 的阶段分类与有限实际 Write 恢复。该 Native 窗口没有 Flush Start refusal，不声称两种 refusal 都被实际观测；没有读取 descriptor 私有内容、Invocation result 或证明完整 Block terminal custody。观察器为 C3 增补版本，未声称未修改的原 strict driver 验收。C5 writer、整局压力/预留、普通启动、F1/NORMAL/M1 另按原任务验收。
