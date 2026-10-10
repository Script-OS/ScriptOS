# B1：M1 private handoff v2 局部身份合同与原消费者

## 范围

固定基线 parent：`4a538ad6fd9363de1664acd89c1eeb422cf3dbd9`。本片实现 B1 2.3 的 protected identity 合同前置，不勾选 2.2/2.3/2.5 整体验收。

- 同一 `M1LocalSourceIdentity` 移入原 shared boot receipt 合同，无 machine-generation/boot-handoff feature 条件，不保留旧模块 re-export。身份是九元 provenance 数据，不是 capability/loan。
- 私有页 hard cut 到 `SOSBHP02`、version 2、128-byte header、480-byte body：原 488-byte prefix 后追加 120-byte identity，608..4096 为零；Page/Receipt/InventoryBound 使用 v2 digest domain。拒绝旧 v1 magic/version。
- 完整 tuple 包含 attempt、physical slot generation、source lease epoch、outer source digest、VM kind、logical workspace、local offset/bytes/digest。公共字段与扩展精确关联；M1 window ID 等于 epoch，window bytes 等于 local bytes 的 exact 4 KiB 上取整。
- SourcePresented→BindGeneration→Bound→Frozen/Failed 的原 HiveBase session/platform 与 SoS client/ledger 保留同一身份和原 request/response correlation。合法但不同 VM/workspace/offset/outer digest 或 Some→None 不能重绑原 retained fact。
- M1 success source release 数据回执保留 exact root-set digest，SoS ledger 与其 joint resident receipt 核对。原 materializer 保留 source identity、transaction join 和 actual cleanup receipt；rollback v3 seed 加入 canonical tuple，再由原 ledger/client 核对，Failed wire rootset 必须为零。
- 单 bundle 显式使用 None/120-byte zero 扩展，仍走 v2；它不是 v1 decoder fallback。当前 formal bootstrap 与 formal-c3 native entry 在取得 prepared PTE commit/建表前拒绝 Some；D123 表、domain 和边界已同步。

## 执行证据及边界

真实 host aligned RAM、原 reader/seal/FrameLedger/reservation 执行 sealed parent→两份局部 presentation **数据投影**；设备 I/O 为 scripted adapter，签名 source 为 synthetic 9/4-root 与 approved pair。原 mapper/session 测试分别使用原 aligned page tables、test-only backing/presentation constructors、synthetic HPA 和 host hfence no-op。它们不是一条真实 producer 通路。

原 SoS client/ledger 测试执行真实协议 encode/parse/correlation/admission 代码，retained source/Bound/resident/cleanup 使用显式本地 fixture。新 ledger 负例覆盖相同 local digest/epoch 下不同 workspace 的 cleanup 和错误 resident rootset；拒绝后 phase/sequence 不变，成功 exact retry 保持原结果。

`local_presentations()` 尚无 production caller；原 `publish_and_install` 仍从单 bundle Leased state 获取 source，M1Sealed 拒绝这些 whole-source API。logical manifest workspace→physical WorkspaceResourceIdentity/VMID 的批准映射尚未接线。本片没有唯一 Borrowed、双 VM 原 owner/inventory/kernel/resident/source 联合 typed terminal、Unused abort 或 parent release，没有完整 machine producer、M1 native execution、资源 freeze 或 guest。下一片仍须按 D125/D139 和同一父 owner 分解完成；不得复制 parent ownership或取消 native admission gate。

独立只读代码审查：`independent-code-review.md`，未发现当前 diff 的字段丢失、降级、terminal 串线或 rootset join 错误；不等于运行验收。

## 最终控制

| 配置 | 结果 |
|---|---:|
| original HiveBase host，C4 | 144 tests |
| original HiveBase host，default | 130 tests |
| shared machine-generation + C4 | 319 tests |
| shared no-default-features | 245 tests |
| original SoS formal-c3 + C4 | 1151 tests |
| RV64 HiveBase formal-boot + C4 release lib build | exit 0 |
| RV64 SoS formal-c3 + C4 release lib build | exit 0 |
| RV64 SoS formal-c3 + C4 bin release check | exit 0 |
| RV64 HiveBase default release check | exit 0 |
| RV64 SoS default release check | exit 0 |

共 **1989 test executions / 1616 distinct crate-qualified test names**，十项最终控制均 exit 0。stable 1.98.1，显式匹配 rustc/rustdoc，locked/offline、jobs=2、incremental=0、Rust thread stack=64 MiB，自有统一 target。原有 warnings 保留，未混入清理。源码在最终格式化后固定；最终指纹与五套控制的 test-name index 均保留。

五项失败的中间控制按原样保留：旧 reserved-byte 488 测试 oracle；新增 SoS fixture 的函数签名/phase 拼写；rollback fixture 缺 policy registry 初始化；host command 遗漏 --lib 而编译依赖 cfg(test) 的 harness 非 test lib；新增 host fixture 的两个不存在 getter。已修复相应 oracle/fixture/命令并完成最终控制。中间 source shapes 不冒充最终固定输入。

## 归档与 Git 对账

归档：[20261006-b1-m1-private-handoff.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-private-handoff.tar.xz)

- bytes：`2609208`；SHA-256：`c848dee70b61b6625cc8e612e1a15016e35627b7e463eeead21d0b19c221fb6f`。
- 480 regular members / 479 manifest payload files / 23500325 payload bytes；逐 member bytes 和 manifest hash 已回读相等，路径无 absolute/.. 或重复。
- 保留 147 raw `.d`，251 仓库输入 / 16910577 bytes（compiler dependencies、Cargo 配置与所改权威文档）；每份保留 bytes/hash，提交后逐个与固定 Git blob 对账。236 个未改输入已先与 parent blob 对账。
- 外部 toolchain/registry 输入 457 个只保留 hash；3 项 harness/manifest/generated 输入留存。7 项 relative `src/lib.rs` 从 raw --manifest-path cwd 明确解析；missing=0。
- 额外保留临时 generated test 输入的 hash-index/snapshots、原命令/env/exit、toolchain version/hash、binary hash-only inventory、最终源码/权威上下文、进度快照、diff 与 migration/capture/metadata scripts。未归档 Cargo 二进制或 cache。
- commit 使用 common index lock→私有 index→expected-parent CAS，保留其他 agent 的 index rows/flags 和 WIP。固定提交/push 后再清理本次 `/tmp/scriptos-b1-m1-private-handoff-host-target-20261006`；清理 receipt 保留本地，其他 agent target 不处理。
