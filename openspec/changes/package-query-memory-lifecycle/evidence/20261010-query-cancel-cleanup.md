# Package query 确定未开始请求的退休与 Drop 保留（1.2c 有限实现）

## 实现与不变量

唯一 AnonymousMemory Pending 增加 `start_may_have_effect`：执行 Start 返回成功形状或歧义时在 Invocation handle 解码前设为 true，跨 Pending、Invocation Close、同 request 重试保留。规范 Kernel 拒绝只证明本次 Start 未发布，不能清除以前的可能效果。当前 INVALID 或单次拒绝不证明整个请求未开始。

原 NativeHeap 的退休接点只接受 OWN_GUARD query 的 exact Commit/Decommit，先匹配 request、reservation、range、action 与 sole BackingChange；再核整个请求未开始、Clock/Snapshot/Start、无 Invocation/reply/poison。owned snapshot Close 规范成功后才 consume Pending、abort 原本地预备改动。没有伪造 provider reply、Decommit/Release 或第二 stream；high_water 不回退，MM 原 registry 接受更高 authenticated ID 并拒绝已退休的低 ID。

实际失败原因保留在 DrivenHeapError。仅 AlreadyCompleted/DeadlineExceeded 经上述实际退休后成为 QueryAdmission；只有 Ready、active query、MM/local 均 quiescent 时才可返回 null。epoch、身份、协议与旧 unknown 继续原失败出口。snapshot Close 使用 DescriptorClose 保存操作来源，普通 poll 与清理 Close 的错误都不能因同 status 被误作 query 到期；query driver 立即返回并保留 owner，bootstrap None 保留原三个 transient 的 bounded retry。malformed Close 继续 poison。

query Drop 只使用原 allocator dealloc，保留 committed backing、commitment 与 resident，下一 query 从原 heap 复用；不探测 query liveness、不开始新的 Decommit。query 外仍沿原显式 empty-page maintenance。原 Package Reply.Commit 的取消/到期终局返回 Ok，provider 回到原 receive loop。失败结果不 Describe/copy caller Buffer，成功仍核 late Describe 后无后续 trap 的 copy 区间。

## 实际执行

- host57：mem/runtime 通过，services 的三个旧断言仍预期 query Drop 立即 Decommit；实际 413 passed、3 failed，Cargo RC101，原日志、源和执行二进制保留。
- host58：只更新这些测试期待与显式 Decommit 接口，416/0/0。Source58 后经 Root 与独立 reviewer 确认 Close 来源混淆：Start AuditUnavailable 后 owned snapshot Close DeadlineExceeded 会再试 Close 并可能误报 QueryAdmission。host58 PASS 不代签最终实现。
- host59：最终 source635 before/after/frozen 一致，完整 mem/runtime/system-services 418/0/0，三实际 Cargo artifact 与 stderr Running 匹配的保留二进制共 23,948,736 bytes。新边界含 malformed success、success→Pending→Close→later refusal、不匹配 range/action/reservation、Close失败保持两 owner、Commit/Decommit 本地退休、cancel/expiry与前Start到期、epoch错、skipID、query Drop backing复用、原MM真实registry与Package receive wrapper。
- 普通/清理 Close 的 DeadlineExceeded/StaleHandle/AuditUnavailable/NonCanonicalSuccess 共八组合实际均为4 calls、1 Close，保持原 request/backing/统计/binding。第64普通poll的规范拒Start仅获得第65条 owned snapshot Close，16次规范拒Start未发布 MM 请求；没有第66条或叠加 terminal Close。
- producer31 为 source58 历史：原20调用/17产物、13 Native 与 kernel/bootstrap/HS原静态门通过，保留原实际产物、日志和调用收据。它未包含 DescriptorClose 修正，不能替代最终 source59。
- producer32：最终 source59 原20调用全部 RC0，17实际 Cargo 工件；原 Native proof 15次执行/13 roots PASS。Package peak128080/130800、余量2720；kernel51最大236720/507904、bootstrap64272/65536、restore prefix实际0且同graph SIZE16负例RC1、HS123552/131072。原源码 guard、预算、initial SP/random padding与 gate代码未提高或放宽。原 ABI14 wire/digest、签名 fixtures 与 SYSTEM Source pin 未改变。

独立 v97 reader 对1980 fixed allowed inputs双遍核完整 SHA/metadata，逐源码635×3和九实际test bins匹配 Cargo/Running；Root已完整阅读 reader并双遍物理重核1982项（含report/reader）。这里只接纳其 source/host 范围。最终 producer32/static、归档及发布另有原实际收据，不根据摘要推断 Native query 成功。

## 磁盘与证据范围

原 actual proof 所用68个 host dependency bindings共102276885 bytes在清理前逐字校验并复用已有retained files；final32无额外dependency payload。保留实际producer工件、调用JSON、proof/static输出与target fingerprint metadata后，专属target31/32分别清理1600144925/1600222103 bytes；保护产物与firmware哈希不变。共享host target复用，foreign R/target及历史W未改。

封存采用10个变更source payload与625个已提交archive member精确引用，保留source57/58/59原始路径及历史失败，按完整bytes/SHA/mode去重；不包含machine.raw、firmware或private DER payload。原编译资源报告、未开始退休与实际provider效果是不同事实。

## 验收边界

本项关闭1.2c的实现、有限host恢复闭环与当前RV64/原资源门。真实Native query、caller Buffer、terminal/rollback/句柄收束和随后同Package provider成功仍归2.2；2.3 guest、完整1.2和旧pre-Ready F1失败保持OPEN。host FakeMm提供映射存储及规范结果，不能替代实际MemoryControl/Installed/物理backing；原真实Ready失败摘要也不证明本项已消除其原因。完整F1/F2/M1/login/shell/app/deps及持续Audit压力不由本项签署。

## 封存与独立回读

Root sealer 实际 RC0；单 gzip stream 67,502,156 bytes，SHA256
`16276e18de15492afeb5eb389063f9880fdc8331904ddd5adaf2486dca99d0c4`，
2 parts、604 unique regular members，expanded tar 329,635,840 bytes。
Luna final attempt005 实际 RC0，完整成员 bytes/mode/SHA、gzip EOF/CRC、635 source
的10 payload+625 committed references、29 external wholefiles、68/68 retained
compiled dependencies及54 original host path mappings通过；相同内容去重，不丢原路径。
Root完整阅读最终reader并双遍物理复核其789 fixed inputs及reader/report/attempt记录。
Luna前四次reader schema/dedup计数失败的原stdout/stderr保留；attempt001–003未保存
当时reader/request/fixed-input快照，明确标注缺失，没有重建冒充原件。第四/五次原件保留。

独立review98核最终producer32原资源门，review99核当前604成员和8个原引用档案的
allowed members；两者因filename规则只全文核66/68编译库，不宣称全68。Root完整阅读
reader并双遍物理核其原固定范围。全68编译库的物理核来自Luna及Root相应复核。
本sidecar保存原reader/report/实际receipt/失败记录及Root物理结果、封存与最终normative
UTF8。task1.2c在封存时已勾选，封存后仅本note追加回读事实；manifest/parts不改写。
当前guest32独立运行不并入此封存，真实Native2.2、guest2.3和完整1.2仍OPEN。
