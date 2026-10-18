# 普通 MM 创建：修复 instance 标识域比较

基底为 `03ebb9de518257a7b27d030259cc94b6ccae7483`。本片对应既有 F2 / 2.1y.3a 下的 `ORDINARY-MM-RUNTIME-INSTANCE-DOMAIN-01`。

## 改动

Native checker 的 `instance` 是 Action 的图内 `u16` index；Assembler 的 `InstanceBinding.name` 是本代分配的非零运行期 PackageInstanceId。原 owner 先按 index 找 binding，再把 name 写入 launch Header，两者没有数值相等合同。

MM complete 在首个 Window 前直接比较了这两个数值，误拒合法输入。产品仅删除该等式。完整 target、projection、startup、AS 和 stack 复核保留；运行期名字仍由原 current-MM、retained creator 和 LA/MemoryControl 每次 effect 的门认证。没有新增身份表或 ABI。

新增回归复用原 signed fixture、Source 读回 seam、prepare/placement，再实际调用 complete。Begin 由 fixture 返回 Observation；首个 Window Snapshot 用 ResourceExhausted 哨兵拒绝，验证能够到达该边界并保留原 cancel 意图。它是 MM client 机制测试，不是 Kernel 创建成功测试。

## 验证

证据根为 `target/evidence/m1-20261018/ordinary-runtime-instance-domain-v1/`。

| 层 | 实际结果 |
|---|---|
| 同一回归 | 未修比较时 0P/1F/459 filtered，首 Snapshot 次数 0；删除比较后 1P/0F/459 filtered，首 Snapshot 次数 1。两次实际 binary/.d、源与日志保留。 |
| 受影响 services lib | c4-memory-import + package-verification 完整执行 460P/0F/0I/0 filtered。原方法未删除或改 oracle。 |
| sort guard | 两个整文件 fingerprint 重绑；12 项原测试通过。只增加审计注释、改两 hash，类型、计数、递归下降和预算不变。 |
| fresh producer v3 | 原 20 calls、Native13 完整通过，712 编译输入与 714 审计输入稳定。 |
| 双 MM | 原静态调用深度均 112256B，原有效上限 130800B；text 各增加 58B，其他三段尺寸及可 hash 内容相同。 |
| 双 Kernel | 原各 54 runtime roots、bootstrap、restore 全部通过；bootstrap 64224/64064B，原上限 65536B；调用图最大深度 248432B，原上限 507904B。 |
| 原 strict SYSTEM9 | RC0、21 events、九组 canonical Ready Success 与后继 restore/finish；原执行器 177.869563s，输入稳定。 |

首次 producer 的 20 个构建/装配阶段已通过，但 Native13 在测量 MM 深度前因旧 source fingerprint 拒绝。失败产物完整保留，不能称作栈超限。第二次启动因原工具要求 exclusive target 而在首 call 前拒绝；第三次使用新的 output/target，通过完整原门。

Host460 的 Rust 编译输入与最终源码相同；其后仅重绑了不在 producer712 内的 proof 脚本。原 Host request/receipt 不改写，差异由 `full-library-proof-rebind-correction-v2.json` 单独记录。无关 Shared/SDK/PM/packaging/Kernel profiles 与完整 SourceCaller 没有重跑，也不把旧结果转写成新执行。

Kernel 四段尺寸相同，但 data 摘要改变；Boot aggregate text 增加 32B、rodata 尺寸相同但摘要改变。NOBITS 只比较尺寸。这些都是静态 ELF/调用图数据，未测运行峰值或独立 HS 峰值。

## 当前 Guest 推进与后继阻断

同源 diagnostic-v3 保持只读、complete=false、无 PASS marker。原执行器结果为 FAIL/GDB1、非 timeout，QEMU0、输入稳定，原时间 210.321744s；811 events、333 call/reply pairs。它在后续真实 stop 终止，不是预定诊断早停。

原基线在 Begin 后直接 Cancel/PhysicalClosed。本片已越过该点：Window action6 有 9 次 Success，期间 50 次 WouldBlock；Fill action7 共11次、SealOutput action8共7次、PrepareLayout action9一次、PreparePage action10共11次，最终 SealLayout action11返回 Success。观测只读取公开 frame、固定 Snapshot 的 selector 前3 words及回复；它不是完整 descriptor 或 ordinary Process 身份的独立证明。

随后 Assembler 的 160B Snapshot 成功，出现 `ProcessExitDeclare(status=InvalidDescriptor11, reason=Stage::Assembly14)`，再进入原 stop。本 scope 尚无 LA StartPrepare/PM Start 或 ordinary VU 证据。该新拒绝是独立后继，不能混成当前 MM 标识域比较的残留失败，也不能据此宣称 F2 启动通过。

已确认的空 argv StartupData 与 consumer 要求一个 native-content 参数的缺口另列。typed business Ready、精确 ordinary identity、PM/Assembler 完整 Completion/ACK/Close、父7/8、Device/Unhealthy尾及 M1 继续开放。本片有限完成勾选由独立 review 按最终候选精确 CAS 写入。
