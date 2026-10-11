# F1 本代 runtime target owner 与生产 op2 consumer

状态：2.1x 的源码、Host、Native75、静态预算门、Guest 首次/同盘重启和联合独立运行期验收已通过，metadata 已归档，有限 2.1x 完成。完整 2.1/F1/F2/M1 保持开放。

## 实施边界

同一 assembler 保存 checked candidate 的原 correspondence owned facts、完整
record/source 和原 Action 到 checked instance 的关联。owned facts 只能由原 checked
constructor 产生，没有 bytes importer。原 borrowed/scoped 与 owned 路径共用同一
Native/package-sharing fixed point；实际 owner 的复用 veto 在 prune 前传播到 dependent。

本代 AssemblyRevision/PackageInstanceId 使用私有非零 counters。pending 在 persist
前预留全部关联，原 writer 返回成功且 exact record/Head sequence 一致后才提交名字；
commit 不分配。关联核完整 StoreId、实际 BootContext、批准 workspace generation 与
原 Action。历史对象必须显式选择 previous full record，不能把 latest Head 或插入顺序
当作对象来源。A→B→A 重新选择 A 的关联；新 record 即使复用 PackageInstanceId，
也有新的 AssemblyRevision，不能继承旧 record 的 exact child。重启重新分配本代名字，
不从持久 bytes 导入 runtime u64 或 handle。

SourceSome 保留唯一 NativeHeap 中的 live associations。空页仍逐页 Decommit，live
pages 不 Release；history 的两个数组按实际 retained committed pages 计算最大完整
偶数 pair，并分别整页计费。历史 source 校验沿原 parser 的共同字段、count/index/
realm/policy/末端 wrapper guard 路径，关闭声明 Vec 的保留，返回原 borrowed forest，
防止两数组占满剩余页之后再分配。公共 recovered metadata 仍走完整 parse。

原 Ready 成功后，生产 Entry 从 current committed full record 和原 Action 查出名字，
沿原 finite Clock、canonical 80-byte ProcessSelf Snapshot、LA op2 和 temporary Buffer
Close 获取 exact child，并绑定到同一 association，成功后才进入下一次原 Clock/idle。
post-Ready 失败使用原 ProcessExitDeclare/D90。当前没有普通 NamespaceHandle、MM
Prepared 或 Start；动态 lease/复用和完整 F1/F2 不由此静态及有限 Guest 接点代签。

## 同源验证

Host-v4、Native75 与观察器使用同一 652 项 producer source map，canonical SHA-256：
`e319d6e70dcf99121034acd91735d8b9289d862ba48283d545c79cec18589424`。
固定 nightly-2026-07-20，原 offline/locked、jobs=2、incremental=0 和资源上限保持。

| 门 | 实际结果 | 原收据 |
| --- | --- | --- |
| 完整 Host-v4 | 98 actual binaries；4313 passed / 0 failed / 34 ignored；192.267812417 秒，inputs_stable=true | `target/evidence/f1-runtime-target-owner-host-v4/receipt.json`，886427 bytes / `4857ac91bb14df173e1d91ebcbffdec4f066100f884ba09cfe191a1b6366d35d` |
| Native75 原 producer | 原 20 calls、17 executable bindings、Native13 Stack/SP 门；RC0，188.710767458 秒，source_stable=true | `target/evidence/native75-producer-v1/receipt.json`，2081 / `d8018f53f9f63013a9cfbbeeba9cadceeb20c7f5b70f9d81c5a8f3a20fd172db` |
| 原 kernel/HS 静态门 | 两侧各 53 positive roots，frame16 restore-prefix 各 RC1 负控；HS 13 tests/56 negatives；SYSTEM assembler 118992 ≤ 131072，Package 128080 ≤ 130800 | `target/evidence/native75-static-gates-v1/receipt.json`，12404 / `cc58d54582ec4da3a621e8598e04843c378cfbc9475c2bc0dfdf00ce4e5e1a89` |
| 当前 55 个完整 type layouts | actual normal compiler blocks、同配置非启动 debug oracle 与全部 selected DWARF CU 的字段、variant、size/alignment 一致 | `target/evidence/native75-layout-gate-v1/layout.json`，54810 / `0e003e8813cb0077fdf89008ead5cc6053f46f3801419aa0c01977ccb994a8a0` |
| 当前 normal code/metadata 独立核验 | 旧 50 types 加 5 个 LA parent/scope 类型，完整闭包 55；20 行 private encoding 由当前 SYSTEM ELF 指令核验 | `target/evidence/root-f1-boot-issuer-joint-review-v232/native75-normal-tag-code-review.json`，649237 / `112f69c81fed29f13cd03a4dcc449c0cab0a2075c43071043c5c96ff17a5abf0` |
| public control reader 边界测试 | 10 cases PASS；合成非 identity Sv39/Sv39x4 跨页、坏 PTE、MMIO/RAM 边界、启用/读取/query 失败恢复、hgatp drift | `target/evidence/native75-control-read-tests-v1/receipt.json`，1205 / `05935be116bee320dcc46799fff41dc8b00416c5c8d074efac4d5aeccf6db8a7` |

Host 覆盖 borrowed/owned 对应结果、provider/share/order/veto、显式旧 record、A→B→A、
names counter MAX、child 不继承/重复绑定拒绝。原 parser 的截断、逐字节变异与 trailing
输入核两条路径结果及零分配；dense framing 只测 parser，不能冒称已通过完整 composition。
NativeHeap fake 在实际 retained page 情形保留 sentinel、完整分配两数组再清理。

当前实际 SYSTEM kernel 为 2566848 bytes /
`81bfd7eb29781e24ef9ecff5f4633983512f1b973d535202bd25dafc646609b8`；
实际 assembler 为 680824 /
`57e121fc46a46a3f2165a09f1ff041156c1d010a406921c811bdda15eb6df5b4`。
debug ELF 35897120 /
`da3888175e0055f87446ea600e98f17def8c2758f3d354a5d9ee48f474e6f634`
仅用作 type oracle，不以 debug PC 代签 normal 指令。

独立 v231 已整文件核 Host4/652 源和 sort 更新；v232 producer/static reader 对 1098
个 physical inputs 双读，20-call/17 executable、原 Native13、kernel/HS 门通过。
原报告为 `root-f1-boot-issuer-joint-review-v232/native75-producer-and-static-review.json`，
688878 bytes / `d4c82bcb9bdf45f7715a603d3278cfade7a355ec16859cc70f80e1b1852108bc`。

## 不可变失败历史与观察修复

Native74 原 20 calls 完成后被原 sort source fingerprint 拒绝，RC1，未运行 VM。
对三个被修改的原 source 逐项审读，只更新审计 pin；原算法、sort 类型、64/2048 上限
及递归预算不变。原 10 项 sort 测试通过；审计记录为
`target/evidence/f1-runtime-target-owner-sort-reaudit-v1/audit.json`，2861 bytes /
`e6e399859f6a748b065f4b6f410a08c0a5169bbe3140164960fc771672335aff`。

Native75 first-v1 实际 FAIL：outer RC1/496.653833917 秒，非超时；九个 canonical
SuccessReady 与 post-nine restore/finish 已观察，Clock request/reply 成功。观察器随后
把用户 VA `0xabe55c50` 直接交给 debugger memory read，被 MemoryError 拒绝；尚未
观察 Snapshot reply、Narrow 或 exact child。严格 reducer 因第 22 个 failure event
拒绝，不以 GDB RC0 代签 PASS。此结果不证明产品 Snapshot 失败。

first-v1 strict receipt 为 18308 bytes /
`768c0290bf68342be54146319cd9aecc37090c66e9a3db5c1971b3a61eb1655c`；
outer receipt 为 14539 /
`6980445059099853bc212c831a4f594bbf273053d874a0d7532be30a2177d1e8`。
原 12 files、停止盘、sidecars、执行过的 helper 与失败收据保持不变，不重跑，也不作为
同盘重启 seed。独立 v233 整读 700 inputs 接纳这一失败归属。

first-v2 在 root turn 被中断后确认全部 runner/QEMU/GDB 已停止：原 exec handle 缺失，
OS 全进程匹配也为空。此轮只有 17 events/8 Ready，factory/op2 rows 都为零，strict
与 outer receipt 均未落盘。独立新中断记录为
`target/evidence/f1-runtime-target-owner-first-v2-interruption-v1/receipt.json`，6173 bytes /
`3f7b8b4856a3b7614446627dc208e840de299a147be9b85307950c6dade80a3c`；
结果为 INTERRUPTED_INCOMPLETE，product_result/outer_returncode 为 null，不能归为
产品失败或 Guest PASS。部分原件全部整文件哈希稳定；不重跑 v2，不作为 restart seed。

first-v3 实际 FAIL：outer RC1/514.815610125 秒，inputs_stable=true；strict 非超时、
22 events/9 canonical SuccessReady、三份 stable factory。原公开 Clock、80B Snapshot、
Narrow 请求/回复都成功且同 caller/frame/PC+4；Narrow 返回 child raw
`4785076650901513`。随后观察器在 child caller-local grant 比较处抛错，未记录 exact
child/Close/后继 Clock。outer receipt 29704 bytes /
`a4d6604391db0fc4730931407caf2cd4d8daecbd1e4f86047e04d15c2285fe5a`，
strict receipt 18299 /
`9c2d8a00610475a471f06ddbede0aaafcf7a291644243b113e8be086ecf4c885`。

原 `derive_system_launch_authority_for_process` 使用 `install_kernel_handle` 为 child
安装 canonical zero GrantBounds/RevocationStamp；有限 authority 仍在 child LA scope
与 parent lineage 中。v3 错把初始 factory 的 rights1/finite deadline/budget1 套到 child。
旧证据没有保存被拒的实际 grant 值，不能以源码预期代签实际值。fresh-v4 只改该谓词到
原 canonical 全零并实读 RevocationStamp；完整 finite scope/parent/name/accounting 门保留，
生产源码/ABI不改，原 v3 不重跑、不作为 seed。

独立 v235 核当前 SYSTEM ELF 的 for-process 整函数 549 条 actual instructions，并核
七条 zero stores 对应原 GrantCeiling 的 revocation、deadline、rights、budget 和 depth，
以及到原 HandleTable<32>::issue 的实际调用。原 55 类型已经覆盖这些字段，无新增 LLVM
或 type oracle。失败归属、150 条 physical8 两阶段复原及 zero-grant 来源报告为
`target/evidence/root-f1-boot-issuer-joint-review-v235/native75-first-v3-failure-and-child-grant-review.json`，
231052 bytes / `58e59c401381d2be4e92bdffb857fd32495adeeb25412846f026e58695f1401d`。
该代码证明支持修正观察预期；仍不代签 fresh Guest 的实际 grant/Close/后继 Clock。

fresh candidate-v2 使用已验证的 Process.address_space_satp 与实际只读 hgatp，完成
Sv39/Sv39x4 两阶段翻译。每次 physical8 read 必须处于实际 QEMU virt 512 MiB RAM
`[0x80000000, 0xa0000000)`，最多 160 次；leaf/nonleaf、保留位、权限、alignment 和
canonical VA 均核验。不假定 VA/GPA/HPA identity。QEMU debugger memory mode 先
query0，启用后 ACK/query1，finally 恢复并 query0；不写 guest CPU、PTE 或 bytes。

原 strict observer literal、所有函数/class/main AST、21-event reducer、12-file 集合及
1800 秒预算逐字/结构保持。补充 sidecar 只延后原 post-nine stop，以观察生产 caller 的
10 个顺序点：Clock request/reply、Snapshot request/reply、Narrow request/reply、exact
child published、Close request/reply、after-owner-bind Clock request。private owner bytes 不读取；
最后一点结合 actual normal code 的 bind-before-next-Clock 顺序验成功 binding。

## 当前 Guest 与独立收口

fresh candidate-v4 保留已执行边界测试且在 v3 实测成功的 control reader AST，仅修正
上述 child grant predicate 和独立路径。单次 launcher 以独立 host session、关闭 stdin 和
独占日志启动 first-v4/restart-v4；实际 OS PID 在执行时核活、终态后均已退出。
launch 的 STARTED 不构成 Guest 验收。

首次 v4 实际 PASS：strict 485.615279416 秒、非超时，outer RC0/486.51208 秒、
inputs_stable=true；原 21 events/9 canonical SuccessReady/post-nine restore-finish、三份
stable factory 和全部 10 个 op2 阶段通过。strict receipt 为 18164 bytes /
`a8c5b7634f8641fbac6b1a993596fca90b4f4cdaa03e6b00293a54000a68b320`，
outer receipt 为 32770 /
`3644dd06bd2a491b67d00cc6494e2addc8cae52edb538f58d381b98ef127428c`。

实际 child 为 LA slot10/generation1，target names 为 AssemblyRevision1/PackageInstance1，
workspace1/generation1，finite deadline104850887670/epoch1、draft1/resource2；parent
slot9/generation1 的 child count 为1，draft2/staged0。caller-local generic GrantBounds
五字段与 RevocationStamp 两字段实测全零。temporary Buffer Close 为 Success，原 local
slot 为 Vacant/next generation131。绑定后的 Clock **请求**观察到相同 child/parent 的完整
metadata，不声称该 Clock 的回复，也不读取 private owner bytes。

独立 v235 完整双读 707 physical inputs，含当前 652 源、actual strict 12 files、冻结
observer/normal ELF，并独立复原 150 条 physical8 的两阶段翻译。有限首轮报告为
`target/evidence/root-f1-boot-issuer-joint-review-v235/native75-first-v4-runtime-review.json`，
234243 bytes / `3996940ce1f8efd47d6db8ecd9ef780888ba7753e778bc9648b8656b74d1d2ea`。

restart-v4 单次执行，以 mandatory parent strict SHA 绑定上述 PASS 收据与完整停止盘。
该轮实际 PASS：strict 783.87340925 秒、非超时，outer RC0/785.239220792 秒、
inputs_stable=true；原 21 events/9 canonical SuccessReady/post-nine restore-finish、三份
stable factory、完整 10 个 op2 阶段及原 12-file 集合通过。strict receipt 为 18296 bytes /
`6da416baf3595a30f348d3f3103d18607c4433c2e30427512cec8b24c87ebb0b`，
outer receipt 为 34920 /
`cffdd5cb4d5bbe2169aaf10b66d38507f36c217cdf34e47f62d56925fe9e54ce`。

重启实际 Clock 回复为 `[Success, 7832912730, 2, 0]`，canonical descriptor 六词为
`[1, 1, 107832912730, 2, 1, 2]`。exact child 的 target/workspace/scope/parent 和首轮
相同，有限 deadline 为107832912730/epoch2，generic GrantBounds/RevocationStamp 仍全零；
temporary Close 为 Success/Vacant next generation112，后继 Clock 请求保留完全相同 child。
此轮也完成 public80B 的150条 physical8 两阶段翻译与 debugger memory mode 恢复。
两次运行从各自当前 owner 分配名字，数字可重复；当前观察到 ClockEpoch1/2，不作所有
新 VM 必须数值递增的合同。

独立 v237 完整双读 714 physical inputs，含当前 652 源、两轮原 strict 12 files、
冻结 observer/normal ELF 与 mandatory parent/停止盘绑定；分别独立复原 150 条
physical8 两阶段翻译。两轮全部 21 events/9 canonical Ready/三份 factory/10 op2
阶段通过，八个原 launcher/driver/QEMU/GDB PID 均已退出。有限联合报告为
`target/evidence/root-f1-boot-issuer-joint-review-v237/native75-restart-v4-and-first-pair-runtime-review.json`，
240412 bytes / `2c4359dfaed6d870119d80a40061e116ea1dea97f75195bae85ea5a882965294`，
result=PASS、inputs_stable=true、finite_2_1x_runtime_accepted=true。最后一个 Clock
仍仅为请求；完整 2.1/F1/F2/E2/M1 和 login/shell/app/deps 均未完成。

最终 `OPENSPEC_TELEMETRY=0 DO_NOT_TRACK=1 openspec validate c5-native-application-launch --strict`
为 RC0/valid；18 个 owned files 的限定 `git diff --check` 通过。foreign docs 保持独立。

## 保全与磁盘

Host-v1..4、Native74/75 和 debug75 的 owned cargo caches 在 original/retained whole
hash 核对后清理。Native75 删除 1650645228 logical bytes、保留 1019 个当前 compiler
outputs/.d；debug75 删除 299218800 bytes、保留 49 个 compiler outputs/.d。两项合计
1949864028 logical bytes，不代表物理磁盘回收量；原 A/debug/type/code/logs 保持稳定。

清理收据分别为 `f1-runtime-target-owner-native75-cache-cleanup-v1/receipt.json`，
462702 bytes / `b49307366476f76017186f56b501395d44c3661908e3b85eb32728d1425cf899`，
及 `f1-runtime-target-owner-debug75-cache-cleanup-v1/receipt.json`，22274 /
`a42640f89c8df1ecafcc0b7c8b6775a94a6b304fa9683057ef925257e448cc5d`。
这些路径均位于 `target/evidence`。

外部 durable archive 已单次执行并整读验证 398 个成员、10290355 member bytes；全部
member SHA、JSON parsing、gzip CRC/EOF、tar zero tail 和 original inputs 稳定。
归档为 `/Users/lordcasser/workspace/scriptos-evidence/f1-runtime-target-owner-20261011-v1/initial-metadata/metadata.tar.gz`，
1515688 bytes / `83b68b6b3fea6c6953e6476369e84e5c194ea97347233788640a501b8c155c5e`；
同目录 manifest.json 为 217020 /
`6b7ac419f5cb4e59b76e99311323b08557ca658abe40dba13647e3f94244ee54`。
原收据 `target/evidence/f1-runtime-target-owner-metadata-archive-v1/receipt.json` 为 963 /
`69dfd162990a72905699404547e6605d6e1c256cfc85ffffea7a8f66ede86b82`。

归档只保存 JSON metadata 与 body 原件的路径/大小/SHA；完整独立报告全部 reference-only，
source/tool/observer/compiler diagnostic/log/ELF/rlib/raw bodies 保留原路径。SOURCE、private
key 与 entropy payload 未由观察器或读回 helper 打开。其它 agent 的文档/构建保留原状。
