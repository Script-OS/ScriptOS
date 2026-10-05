# BootstrapPreparationRecord v1

C4 assembler domain 4 的无用户准备输入；依据
[2026-09-10 裁决](../../../openspec/changes/poc-to-target-cutover/c4-provisioning-decision-2026-09-10.md)
与[十一根实施设计](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
它保存“准备哪些输入”，不保存本代已经 Ready、已认证或已激活。不是 journal：没有主体分配，
也没有跨对象业务原子事务。一份 immutable 记录加一个固定 Head Ref。

对象身份使用原 RawObjectId，不新增 PreparationId。孤立对象不是准备事实。record 不携带
User/membership、Credential 状态、Identity 恢复观察、易失句柄或 BootGeneration。

## 格式与边界

全部整数 little-endian；无对齐填充、未知版本拒绝、reserved 必须零、长度必须覆盖全文。
128-byte header 后接原完整 [SOSBCAT1](bootstrap-package-catalog-v1.0.md) 字节。上限
128 + 154532 = 154660 bytes，落在原 raw 单对象 256KiB 限制内。

| offset | bytes | 含义 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSBPR01` |
| 8 | 2 | revision = 1 |
| 10 | 2 | header bytes = 128 |
| 12 | 4 | total bytes = 128 + catalog length |
| 16 | 32 | CatalogBinding.store_id |
| 48 | 32 | CatalogBinding.object_id |
| 80 | 8 | CatalogBinding.byte_length |
| 88 | 32 | CatalogBinding.commitment |
| 120 | 4 | normal_workspace_count = 1 |
| 124 | 4 | reserved = 0 |
| 128 | variable | 原 canonical catalog 全文 |

header 中的 CatalogBinding 必须与正文 catalog 一致：独立 store、实际全文长度、完整
SOSBCAT1 语法、catalog raw ObjectId 与 catalog commitment 全部重算后相等。
`normal_workspace_count` 只能是 1。catalog 正文仍不携带 User、workspace 数字、capability
或已激活 Assembly。

record 的 raw ObjectId 按原 raw 对象域对 **header+catalog 全文** 计算，不能与 catalog
ObjectId 或 catalog commitment 互换。

## Head

Head 键为 BLAKE3(`ScriptOS Bootstrap Preparation Head v1\0`)，只在 assembler 的
domain 4 解释。不截断摘要。提交路径是原 ObjectPut 再对 exact 旧 Head ID/sequence 做
RefCAS；Head 已指向相同有效 record 时复用。本格式文档不授予 raw 写权限。

下代恢复先读实际 session/Head 并验证完整 record。与当前 selector 一致也必须重新取得
当前 Package 验证，不能从旧 record 恢复 Ready、用户认证或运行权限。结构合法
但 catalog 已过期时，重建当前输入并以 exact CAS 替换 Head；损坏或来源失败不能当空库。

## 当前实现与验收

shared 有界无分配 codec 已落地（`crates/shared/src/bootstrap_preparation.rs`）。
Head 恢复核心已落地（`crates/system-services/src/assembler_preparation.rs`）：空 Head
不是空库误报，损坏不能当空库，过期 catalog 仍返回 record。assembler 独立 raw
client（`assembler_raw`）已把 session/Head 观察、分页对象读和 ObjectPut/Head RefCAS
接到该核心；目的地仍是 caller-owned，不加 156KiB BSS。Head 已指向相同 record 时复用，
不重复提交。恢复得到的 exact Head ID/sequence（或已验证缺席）一直保留到 persist；
写入或复用前重读 Head，出现、消失、换对象或仅 sequence 改变都以 HeadChanged 停止，
CAS 始终使用恢复时的原值，不能把后来的观察改作提交基线。
Package 接口已增加有界 ReadCatalogRange。Native assembler Entry 在 catalog/raw 两个 Ordinary 窗口取得之后
走 recover、DescribeCatalog、catalog range 与 persist。D139 的 seed 不等待 Identity；
Identity admission 仍由后续普通用户 launch 单独核验。receipt 与全文必须
分别绑定独立 selector，action/node 数量和 forest 顺序下的 exact revisions 一致后才持久化；
失败不进入 ObjectPut/RefCAS。准备 codec 目的地来自 MMNativeHeap 分配的 `MAX_BYTES` 缓冲；
成功后先 dealloc、decommit、release 并确认 heap 已释放，之后才提交 Ready/idle。返回函数
栈只承载短期控制流，不作为持久准备数据缓冲。匹配当前 selector 也不从旧 record 恢复 Ready。
原 [C4 出口复核](../../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)
记录同链新盘与同盘重启两次真实消费者、五次 mount 对照、十一根故障资源闭包及审计对账；C4
phase exit 已达。记录中的 assembler preparation 是无用户输入：未创建 User/AssemblyRevision，也不授予
Ready 或普通用户激活权。当前阶段状态见[phase 游标](../../../openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md#1521-当前-phase-游标2026-10-03)。本段只投影既有出口，不表示本格式的 host corpus 重跑了 C4 guest 验收。

raw mutation 的 transport、terminal/close、协议或 progress 异常均停止后续业务；
迟到成功只用于原 invocation 收尾，不允许新 Abort/Commit/CAS。仅 WriteObjectChunk
正常终结并返回 canonical provider 拒绝时，才尝试一次原 operation 的 Abort；Abort
本身的失败继续向上传递，不隐藏未知效果，也不在同代重试。

host 原始 raw 事务语料覆盖孤立 ObjectPut、坏 preparation 内容，以及替换 Head 的
每个 Write/Flush 前缀。每个前缀重新 mount 并完成原 RecoveredOpen 事务后，再调用同一
preparation 恢复核心，只接受旧或新完整 record 的 exact ID/sequence。该语料不运行
Native IPC、provider staging 或十一根 QEMU；这些证据仍属于 OpenSpec 5.6–5.8。
