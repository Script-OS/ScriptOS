## Context

`RecoveredJournal` 有界保存完整 metadata 链，逐条核 Published/Existing 的 immutable revision Ref，注释明确不验证 contents、claims 或 current trust。Native raw adapter 只向它提供 journal bytes/Refs；后续 complete verifier 只消费 `VerifiedCatalog::publications()`。两段分别有通过的测试，缺少“catalog 外成功历史”组合测试。

raw Ref 认证只证明根对象 claim/索引关系，不递归解释 Package record 的 child IDs；canonical root 可以存在而 child closure 不完整。因此不能用 raw mount 或 revision Ref 成功代替上层闭包检查。

## Goals / Non-Goals

**Goals:** pre-Ready 成功时完整历史中的 Published/Existing 有可验证的原持久成功事实；错误来源/不完整闭包失败且不保留可用观察；当前 catalog admission 仍核本代独立 trust。

**Non-Goals:** 不实施 Promote/enrollment/C5，不新建 journal、publication registry、checkpoint、GC、sealed cache 或服务专用 D90 路径；不扩出长期 ReadBorrowed consumer；不把旧成功恢复为当前用户执行权。

## Decisions

1. 以既有有界 history 为遍历来源，在 Native Entry 的原 pre-Ready 流程完成成功记录检查。metadata 核心仍返回历史字段，不制造授权；不得仅加强 catalog 节点循环而再次漏掉其它 revision。
2. Published 核 exact candidate root ID/length/recomputed revision、对应 Ref winner/sequence 与完整 winner closure；Existing 同时核原 candidate binding 和独立 observed winner，不能把后到 candidate 当原 winner。具体检查复用原 codec/binding/mapping verifier，禁止维护另一份 closure 判断。
3. 历史完整性与 current-trust admission 分开。bytes/claims 完整但当前 roster/key/epoch 已不再接受的旧成功历史继续保留；当前 catalog 选中节点必须通过本代 selector 的完整 Native/trust 检查。不得因遍历旧历史而强制所有过去签名重新获得当前准入。
4. pending Prepare 可以缺子对象；NotPublished 保持历史终局，不能按今天的索引反改。当前 Prepare 若索引表明 publication 已发生，按原 reconcile 语义核成功事实，不能只接受 metadata 或凭此擅自补 terminal。
5. 任一读/长度/hash/claim/binding/闭包错误先 invalidate 再进入原失败出口。资源/读取预算不足返回未完成，不能截断历史或跳过非 catalog 条目。
6. 继续使用既有 root-local 有界存储和 MM scratch，不增加平行缓存/持久实体。新增 I/O 和 verifier 调用需要重验实际页数、完整调用图、heap 高水位和 Audit spool；必要容量按真实成本核算，不放宽失败判定。

## Validation

- 临时 proof 改成修复后的组合负例：有效 B catalog 不得掩盖 catalog 外 A 的缺失/错 child closure；同时覆盖 Published、Existing 和当前 Prepare 的已发布 observation。
- 原 raw ObjectPut/claims/RefCAS 构造 A/B 真实持久 corpus，恢复只消费原 bytes；验证根存在但 child 缺 claim 的输入不能通过 pre-Ready。
- 正例覆盖完整非 catalog 历史、同 revision 多次 Existing、空 journal 的 offline catalog；当前 trust 撤销不破坏完整历史但拒绝当前 catalog admission。
- 失败重载须撤销旧查询；容量边界、terminal/custody 错误保留原 fail-stop。
- 运行相关 host、actual Native ELF/完整调用图/debt/signing/raw 门，再交最终 C4 harness 同链验收。

## Risks / Trade-offs

历史全量检查增加启动成本；本来就有完整 prefix 与容量失败契约，不能为提高成功率缩成 catalog 子集。若公共完整验证器把历史完整性和 current trust 耦合，先按原语义梳理最小共享边界，不复制 verifier、不撤销历史、不借此推进新包服务 API。
