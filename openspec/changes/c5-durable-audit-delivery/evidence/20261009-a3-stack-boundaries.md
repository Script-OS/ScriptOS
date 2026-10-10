# A3 2.3g：原栈域边界的完整符号身份

本项修复原资源证明的名称豁免。`BOUNDARY` 仅按完整实际符号集合匹配；普通 `_end` 后缀和另一个 namespace 的同 leaf 不再拥有边界合同。原 root 的唯一 leaf 解析、未知 indirect/cycle/missing-size 拒绝、递归界及所有资源预算保持。

## 实际函数与原边界

原 LLVM 反汇编会将与后继 FUNC 同地址的 NOTYPE extent 标签用作 header。例如实际 kernel 的 `formal_restore_leaf_end` 在 0x53c，与 `formal_kernel_idle_entry` 同地址。原 graph 已读取同 ELF 的 FUNC 表却仅使用 extent；现在只在该地址存在唯一实际 FUNC 且 header 本身不是 FUNC 时选用其完整 FUNC 名称。真实 FUNC header 保持原身份，多个 FUNC alias 不作猜测。既有 graph fixture 将 callback 的 header 换为同地址 NOTYPE `_end`，原 expected edges 不变并通过。

五个既有显式边界名称保持。terminal/PM terminal/kernel idle/resumable idle 在 Rust continuation 前装入各自 idle SP。Restore 则先调用 `formal_active_sie_mask_rust`，之后才装入用户 SP；原 51 根将 restore 当边界，单凭 assembly 不写当前栈不能约束该 Rust 闭包。原正式 S 门现复用同一真实 graph，以 **LIMIT 0** 单独强制该 pre-switch Rust closure；失败阻止交付。当前实际结果为 0；仅将同一 graph 中该函数 SIZE 从 0 改为 16，原 AWK 实际 RC1、`FAIL formal_active_sie_mask_rust 16`。没有新增运行时字段、owner、栈或工具。

唯一 `formal_resumable_idle_entry_end` 是原 fail-stop 的地址，实际首指令为 0x58c 的 non-linking self jump。原完整 S 已校验该精确自跳合同。为其加入明确 SIZE 0，让原图正常计算；它不是新的 boundary，也没有恢复 `_end` 豁免。实际为两字节 `c.j`，与原 normalizer 接受的 `jal zero` 语义一致；下一 FUNC 紧接在 0x58e。

## 反例和真实工件

复用已有 `verify_formal_call_depth_fixture` 入口，保留五组旧 fixture，加入两组：九个拒绝 root 覆盖 ordinary `_end` 的超界、missing SIZE、UNKNOWN、自环，以及另 namespace 同 leaf 的四种拒绝和普通对照；三个 exact boundary 对照覆盖普通名称、`_end` 名称及完整 mangled 名称。七组真实执行和原 graph fixture 比对均通过。Luna 草稿未经执行且有两个测试没有经过 `_end` callee、两个 missing 诊断的 via 坐标不准确；Root 修正交付文件后执行，原 UNRUN 草稿保留。

实际使用已交付 producer17 工件，未新建 Cargo cohort：

| 门 | 实际结果 |
|---|---|
| SYSTEM9 / NORMAL4 Native | 全 13 根 RC0；峰值/限额及完整报告与 2.3f 相同 |
| kernel bootstrap | 64272 / 65536 |
| kernel runtime | 原全部 51 根 RC0；最大 236720 / 507904 |
| 正式 restore-prefix | 0 / 0；同图 SIZE 16 负例 RC1 |
| 原 HS | 123552 / 131072 |

当前 634 compiler 输入与 producer17 完全相同；本项只改两份 AWK、原 graph fixture、原 S 和四份 depth fixture。Native 函数与共用 BLAKE3 prefix 的原字节 hash 保持；没有提高任何预算，也不把本项当作动态栈、压力或 M1 验收。

Root v1 已实际执行七组 fixture、原 graph 比对及 13 Native 全部 RC0，然后 readback 包装器错误地要求 fail-stop 在四字节范围内仅有一条 `jal`；实际 compressed self jump 为两字节，范围还包含下一 FUNC 首指令。保留真实失败和原输出；v2 从冻结输入/逐字原脚本/完整输出采用已过 13 根，仅继续剩余 kernel/HS 门。独立 review 要求将外部 zero-prefix 证明接入正式 S 后，v3 核 S 只插入该 kernel 片段、Native 函数不变，保留 13 根原执行，验收新增正式 kernel 接线及 frame16 负例。v2/v3 与原失败历史分别保留，没有把 readback 失败称为产品门失败。

Root adoption 实际 RC0，receipt SHA256 `b1f1f369515fdec7dc17ccb39d967b4e2f20e4bf01804785318bc3362178a8c4`。独立有限审查实际 RC0，246 固定输入三阶段完整字节/metadata 稳定，report 113127 字节 SHA256 `1a7c3ff259144e4f0183fa22f46be21e59d3e094ed57a1282bd8dcc0336bb8c8`；核逐 ELF 的完整 FUNC 多重集、真实脚本/输出及正式 prefix 接线。Root 对报告完整 bytes/JSON 读回并保留独立范围限制。F1 同盘重启的真实 1800 秒超时仍另行开放，未改变超时、原 strict reducer 或旧失败证据。

## 最终封存

实际 archive-v1 RC0，265 tar members / 264 payload，gzip 18668796 字节，单个不超过 40 MiB 的分片。重拼 SHA、所有 regular member 大小/mode/SHA、输入 after 稳定和 gzip EOF/CRC 通过，临时完整 tar 删除；本项未创建 Cargo target。见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-stack-boundaries-manifest.json)，SHA256 `f4099b85bb8fd506bc79fdcba9b6b4a3f9938a302ac19a0801c5bc0805c17b49`。归档 note 是本段追加前快照；OpenSpec strict 实际 RC0。
