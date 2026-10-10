# B1 2.3-sealed-root-image-validation：原 Bound ledger 复用实际 image 校验

固定父提交 `31a25f1514c565a892f47da55b8a1619329b5855`。产品只改原 `boot_resident_gateway.rs`（155 insert /70 delete，113779B / SHA-256 `4ea98092b7a2f14eb4001fae7b7fefadd87a02085701c40e201d69932f166396`）。同一原 ledger 以完整 `BootResidentGatewayBinding` 加原 immutable source address/length 固定输入；address 仅用于比较 byte borrow，不解引用、不提供身份或授权。外层原 local tuple、physical workspace/root、Bound source、publication/Closed 和 parent release guards 继续提供 authority。

首次实际 root 沿原 BootBundle parser、实际 plan digest 和 canonical RootImagePlan parser 取得 mappings、image object index 与 exact packed byte count，作为 scalar facts 存入原 ledger。ZeroPrivate 仍只验证 plan。首次 CopyPrivate/CopySealed 验实际 image kind/digest/exact packing 后保留原 object record；后续 fresh Initialize 逐次核原 object/page identity、root/mapping/page、policy、source digest、checked offset/length/range，从同一 immutable source 借用精确页。缓存不持 borrowed reference，不新增 owner/registry；生产 storage 逐字段初始化，没有把大 ledger aggregate 放入启动栈。

warm guard 在 replay 前核完整 binding、source label/address/length，拒绝错误输入且不覆盖原 operation journal。原 Frozen/source=None 的 Acquire/Initialize/Seal 禁止门仍先于 replay，合法同 binding 的 Scrub/Abort 继续沿原终态。Closed/parent release 的实际 owner 证明沿前一已验收 composite/source-projection 子项；本片 host ledger source=None 控制不冒充物理 source 关闭。

## 原消费者与反例

最终原组件 helper 冻结后由 Root 再执行原 resident module 串行 suite：**17 passed /0 failed /exit0**，包含10项既有控制与7项新增控制。Luna 的8项 exact controls（7新增及既有 actual object digest mismatch）和17项 module 日志另行保留，不合并为更多 distinct tests。

相同最终四-mapping fixture 的固定31a hot-page 反例，在 exact page bytes 独立 oracle 成功后，第二个 fresh code page 仍调用 plan hash/image hash/plan parser `(1,1,1)`，要求 `(0,0,0)` 导致真实 exit101；最终候选首次 copy `(1,1,1)`、fresh hot CopySealed 和 CopyPrivate `(0,0,0)`。Zero first 为 `(1,0,1)`，随后首次 copy `(0,1,0)`、后续 zero/copy均0。oracle 使用原独立 BootBundleView/RootImagePlanView 与 canonical mapping，不读取 ledger cache。

覆盖 same operation changed digest Conflict 后 exact Initialize response bytes replay、foreign boot generation/lease/workspace/bundle、同地址错误 source digest label、不同地址/长度；same Acquire identity 的 root1/mapping4/page2 真正到达 semantic SOURCE_INVALID，resident read/write/sentinel 不变。旧 Initialize-only root/mapping/page mutation 属于原 slot identity 拒绝；object generation0只在 canonical wire constructor 被拒绝，均不称为缓存消费控制。实际成功 Seal 后 source=None 拒绝 Acquire/Initialize/Seal replay、foreign Scrub零副作用，同 binding Scrub及未初始化 acquisition Abort成功。

实际 image digest 正确但 canonical plan expected4页/image5页的反例，使用 mapping3 的 **CopyPrivate** 和原 canonical source offset，实际首次 plan hash/image hash/plan parse `(1,1,1)` 后拒绝，resident read/write为0。初版误用 CopySealed 只测 policy mismatch，保留为 excluded attempt，不能作为 packing 验收。原 actual plan/image digest mismatch 反例继续通过。

计数只覆盖 helper 中本模块直接两处 `boot_object_digest` 和一处 canonical plan parser，转发原参数/结果；不是所有 shared hash/parse 的总计或 guest 计时。移除 counter forwarders、恢复三处原调用及 cfg(test) 边界新增的一行空白后，全 production prefix normalize 后与冻结候选逐字节相等，完整 test/bridge diff、fixture inputs、argv/env/exit、source before/after 归档。helper device cfg(test) 沿用前片旧夹具，production prefix仅一个 host Err 类型注解；scratch lib另桥接原 DMA imports。M1/boot_store/reservation copied inputs来自固定31a，其他 accepted host adapters保留实际出处；不宣称整 helper 全文件都等于当前产品。

## Native 与 canonical HS、静态资源

Native `scriptos-rv64.json` formal+C4 release lib build、default lib check均exit0。canonical HS使用原 none-elf target、linker与原 panic/stack-size/outliner flags，actual Cargo JSON选取 ELF，完整 `_start` 链最大 **123584/131072**（余量7488），原11项合同控制通过。

- Native HB rlib：3926330B / SHA-256 `b9a6d3bc96b3ac4286e2f4de8b18b245dcb85b392c90d72e43250ae5a3895527`。
- canonical boot 实际依赖 HB rlib：4378994B / `cc045c7037f7c3276bb3ea7844128c6fb4b10d4b006ba98a9aa806d21f51be47`。
- canonical ELF：928512B / `5f5cb89deb91d519509d9aa5dcc986cc982441f1fdb55a63b374a41a90960bac`。

同一实际 ELF metadata 对固定31a accepted ELF显示原 PRODUCTION_LEDGER 1391008→1411904B（**+20896B**），`.bss` **+20832B**，rounded BSS end因section位置一起增加24576B。这是实际静态工件占用，不是运行峰值或批准预算；原 FrameLedger 仍按实际 BSS保护。此占用必须进入原 `2.3-resource-startup` 的完整物理 freeze，不以提高数组/容量或局部guest模型关闭它。

每项 build完成即保留 actual artifacts、Cargo JSON、raw `.d` 和 compiler inputs，未改 repo输入与固定31a逐字节相等，唯一产品input等于冻结 gateway。60份host `.d`（missing0）仅 final target-state、external inputs hash-only，不是 process-level file read trace。helper lock非自身32个name/version/source/checksum tuples与原 lock匹配，不称 feature dependency arrays 全等。最初 Native缺少 `-Zjson-target-spec` 的CLI拒绝、旧零/错误范围attempt和误标 parent-candidate快照均保留并排除正式控制。

本片只关闭 `2.3-sealed-root-image-validation`。actual NORMAL4 producer、唯一 provisioning→两kernel/完整manifest/source、startup物理资源freeze、B4 NORMAL activation、2.5 seed-failure与实际两guest仍Pending。

编译证据封存后，仅清理本项两目录 Cargo targets：1180 regular files /484179968 allocated bytes（约462MiB）；actual host test executables和所有编译 inputs、artifacts、raw `.d`已先保留，APFS共享/snapshot的物理回收量不作保证。清理后全盘剩余约43GiB。

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-sealed-root-image-validation.tar.xz)：10787224B / SHA-256 `c7d75cb1158326bcda0bf16ca6922f41e3bedf332af8a76493654b6c3dabeccb`；998普通成员/997 payload/70190994B，全部member及manifest严格回读相等。归档内report为封存前draft，本文件记录归档hash。
