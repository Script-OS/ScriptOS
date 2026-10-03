# Boot 信任链只读证据库存

基线 HEAD：`2706a0d70cdd232656a2a61047bf7146b5dcbdc8`。只列当前物理文件中的合同位置、函数/测试声明与显式调用接线；没有运行 Cargo、测试、QEMU 或其他构建。函数及测试声明索引不是执行证明。源码仅说明实现事实，不能反向成为架构 authority。未读取、复制或处理任何private key；禁止路径 `/Users/lordcasser/.local/share/scriptos/test-keys/c4-boot-20261002.der` 未访问。

Atlas按skill先 `project(open)` 再对 `shared/{boot_slot,boot_bundle,machine_generation,build_provenance}.rs`、`packaging/boot_bundle.rs`、`sos-kernel/boot_generation.rs` 做了限定查询。多个查询返回零结果并附 `Full structural index already present; skipping lazy extraction`；据此不推断不存在实现或调用。以下行号均用当前物理源码核验。当前索引不声称全仓caller完备。

## Authority 与 task 边界

- `docs/decisions/D123-boot-store-control-authority.md` 定义HiveBase独占受保护boot ranges、boot-control页和IO authority；`docs/decisions/D125-machine-generation-manifest.md` 定义machine policy的唯一编译期输入及boot/provenance key域；BOOT-1计划定位在 `openspec/changes/poc-to-target-cutover/plan.md:5344+`。该计划中的各条 `Progress/Decision` 带日期，是当时状态记录；其中早期“raw reader/selector尚未实现”不能覆盖之后的task勾选及当前接线。
- 线级规范是 `docs/interfaces/storage-formats/boot-slot-v1.1.md`、`boot-bundle-v1.1.md`、`build-provenance-v1.1.md`。`docs/architecture/lifecycle/boot-and-initialization.md:14+` 说明formal boot artifact消费唯一D125 manifest，且boot slot不是workspace事务。
- BOOT-1目标/边界在 `plan.md:5344–5395`：角色无关boot机制、C3六根集成、C4加入root与无用户准备、C5首个普通用户执行。当前task记录：`tasks.md:52` 2.2 B3d签名raw image和stage-only harness；`tasks.md:450` 4.3 provenance roster/epoch；`tasks.md:630,663,772,777` C4 profile、stage-only QEMU、故障矩阵和出口（均标`[x]`）。这些是OpenSpec现存记录，本次未重新执行；plan的`ACTIVE`描述是生命周期/剩余目标状态，不能单看其日期历史段得出当前路径尚无调用。

## 主题 → 当前物理位置 / 测试声明

|主题|规范/authority位置|当前源码符号与调用接线|已有测试声明及证据层级|
|---|---|---|---|
|MachineGeneration唯一输入与digest|D125；plan BOOT-1；architecture boot-and-initialization|`shared/machine_generation.rs:82` `ProvenanceTrustPolicy`、`:146` verify、`:161` manifest；`:422` canonical digest；HiveBase `boot_store.rs:85` `from_validated_manifest`、`:230` exact device admission|shared inline tests `machine_generation.rs:687,729,738,834,880,891,924,976,1007,1035`（host unit声明，不表示运行）。|
|Protected boot slot header格式/签名|boot-slot-v1.1 §slot/header/authentication；D123|`shared/boot_slot.rs:49,61,67` header/view/parser；`:147–204` trusted key/roster；`:224` `authenticate_boot_slot_header`；`:249` payload digest verifier|shared inline `boot_slot.rs:411,439,468,482,516`：canonical bounds/roster/header auth/tamper/序号对账。|
|内层canonical BootBundle|boot-bundle-v1.1 §§header/object/root|`shared/boot_bundle.rs:10–25` constants；`:154–205` receipt/lease/release/rollback事实；`:418–430` `BootBundleView::parse`；`packaging/boot_bundle.rs:52` encoder与`:217` spec validation|shared inline `boot_bundle.rs:979,993,1020,1050,1088,1130,1199`；packaging inline `boot_bundle.rs:468,484,496,508`。都是host codec/机制fixture声明。|
|唯一manifest中的trust roster|D125；build-provenance-v1.1|`machine_generation.rs:82+` provenance policy、`:422+` digest输入；`build_provenance.rs:60–83` 私有字段`VerifiedBuildProvenanceFact`构造门、`:147–176` parser、`:326–378` `verify_build_provenance_attestation`|`machine_generation.rs:687,729,738`；`build_provenance.rs:462,506` 对签名绑定、reserved/roster语义的host测试声明。|
|Packaging bundle生产/外层slot认证|boot-bundle-v1.1、boot-slot-v1.1、D125|`packaging/boot_bundle.rs:52` `encode_boot_bundle` 自校验；`packaging/raw_image.rs:133+` image writer，`:145–154` manifest/bundle核验，`:197–228` 由调用者提供key path读签名材料、拒绝与provenance key id碰撞、roster命中并自验|`raw_image.rs:422,446,460,597,658` fixture raw image/geometry/禁止覆盖/失败原子性。只是host文件fixture，不是生产磁盘运行。未访问题目禁止的真实key路径。|
|HiveBase exact machine policy与设备绑定|D123、D125、boot-slot-v1.1|`hivebase/boot_store.rs:71–90` policy；`:224–253` trusted roster与`admit_device`；`:275–332` authenticated/verified slot与prepared attempt类型；`:1046` recovery；`:1103` `authenticate_slot_header`；`:1143` prepare；`:1320` payload verification|`boot_store.rs:2218,2300,2362,2436,2498,2526,2553,2585,2611,2640,2677,2698` inline host tests：policy、IO范围、control恢复、持久flush、候选fallback、durable InFlight前后payload gate与source closure。未在本轮执行。|
|实际HS raw-slot消费|boot-slot-v1.1的受限reader/boot control；D123/D125|`hivebase/formal_start.rs:6–8` → `raw_boot::start_formal_generation`；`raw_boot.rs:66–84` fail-closed入口，`:86–121` kernel准备/私有handoff发布；`:127–161` policy/device admission、双control页与双slot header读取/认证；`:163–201` 选择候选→reserve source→durable commit后读payload→verify→quiesce/seal。底层`boot_store.rs:546,639–733` policy-bound read path|`raw_boot.rs`无本地`#[test]`声明；相邻机制fixture位于`boot_store.rs`。`tasks.md:52`记录B3d stage-only QEMU验收，但该task记录不等价于本次运行。|
|HS→SoS私有handoff与kernel pair|boot-bundle-v1.1 §§private source lease/handoff；boot-and-initialization|`hivebase/raw_boot.rs:112–120`准备source/kernel/resident/page再publish；`formal_bootstrap.rs:853–914`核对entry/SourcePresented/machine digest/source window和receipt，再调`verify_authenticated_boot_bundle`；kernel读取/验证plan和image `:915–930`|`formal_bootstrap.rs:1664,1750,1782,1804` host trap/mapping fixtures；不证明硬件trap执行。|
|SoS authenticated bundle 与语义计划验证|boot-bundle-v1.1 §§semantic verification；D125|`sos-kernel/boot_generation.rs:1256–1296` `verify_authenticated_boot_bundle`，检查receipt长度/sequence/digest、objects摘要、ABI；`:1300+` root plan verifier声明带`cfg(test)`；`:2353+` source lease materialization helper声明为test-gated|`boot_generation.rs:6155–6238,6423,16662–16823` 多组source fixture与production-shaped boot producer tests。它们是kernel host test fixture，不是QEMU硬件或签名介质执行。|
|正式SoS初始化接线|D125、BOOT-1|`sos-kernel/formal_runtime.rs:4583–4589` 真实formal runtime调用`FormalRuntime::boot_to_pm_active`；`production_runtime.rs:4558+` composite入口，`:4601–4608` 调`begin_production_generation_into`，后续bind与resident commit见`:4614+`、`:4643+`；`formal_bootstrap.rs:904–930` 对private handoff所呈现exact source核验|接线本身是源码事实。与kernel tests中同名`production_boot_*` host fixture分开；不据此宣称本轮硬件/guest执行。|
|BootGeneration变更账本/来源生命周期|boot-bundle-v1.1 §§source release/rollback；D125|`sos-kernel/boot_generation_ledger.rs:1653–1700` ledger持有phase/source/materialization/inventory/rollback状态；`boot_generation.rs:16625+` test helper和production-shaped producer fixture|`boot_generation.rs:15226,15661,16662,16720,16739,16758,16774,16808,16823` 精确测试声明包括source活性/rollback、本地ID推进、bind/失败重试/拒绝重复初始化；仅源码测试声明。|

## 证据层级与时间边界

- Shared codec、HiveBase `boot_store`、SoS `boot_generation`/`formal_bootstrap`的内嵌 `#[test]` 是host fixture声明。Packaging raw-image tests是host文件/fixture raw-image声明。均不能单独证明真实block设备、HS启动、QEMU或公钥生产部署。
- 当前真实调用链源码可复核为 formal start→HiveBase raw-slot acquisition/authentication/durable control→private source handoff→SoS formal runtime boot-to-PM。此处“真实调用链”指编译源中的调用关系，不声称本轮执行。
- dated BOOT-1 progress段反映当时实施阶段；task 2.2和5.7等勾选及相关当前源码须分别读取。C3六根与C4十一根、C5普通用户启动是不同stage；不把C5要求回写成C4证据，也不以BOOT-1仍为`ACTIVE`否定已经完成的子阶段。

## 输入 SHA-256

SHA固定本库存读取的输入文件版本；HEAD如首段所示。

|文件|SHA-256|
|---|---|
|`docs/decisions/D123-boot-store-control-authority.md`|`2427a91fad9df367b8a2f576367004a332faa224e5457abd7c763151fa9bd933`|
|`docs/decisions/D125-machine-generation-manifest.md`|`4f9d00fb38977276b31e5ef16b672fc8539f91dafec97f36dcd9d89c24f9ec5e`|
|`docs/architecture/lifecycle/boot-and-initialization.md`|`39d25c723b1ef2d7a9f8c2b7197a589ae0be46d1733e941500196871304d76c3`|
|`docs/interfaces/storage-formats/boot-slot-v1.1.md`|`b820ae427e56c4e7ebf8e4dfeeb7c39bfa7dfa602a88552104119124f20cf2fa`|
|`docs/interfaces/storage-formats/boot-bundle-v1.1.md`|`3ab93df703f378bb487ccc1260f636c4e136deb977ba979281422ac86ac90db3`|
|`docs/interfaces/storage-formats/build-provenance-v1.1.md`|`22582aac30c7c00d5243d17ebd2413b9c65d09187bedc7f4da59e1e4a6565087`|
|`openspec/changes/poc-to-target-cutover/plan.md`|`4ab6729335b2e75c345d353eee34ca855d289c4444e0ee27292637e661972af3`|
|`openspec/changes/poc-to-target-cutover/tasks.md`|`dfcac6da43b9304e567359896acc1bb3f4153ce96422708b35dada4d5777cb74`|
|`crates/shared/src/boot_slot.rs`|`0fb090b0ca57dca22f4606fa01647d4a664a9c620b24957e57eb1ff7365808bb`|
|`crates/shared/src/boot_bundle.rs`|`7448db0a1d561a41af18729714a812f024a31769d3a26870313bf46563e0b458`|
|`crates/shared/src/machine_generation.rs`|`f934f670e27790c33085596fbcc59052eb008340831d0bccdadb8d065e74fbc6`|
|`crates/shared/src/build_provenance.rs`|`74dc0bcf5dca141fed071bc2311b038a63ca954d810ae7ac6e1b2844dd312bf4`|
|`crates/packaging/src/boot_bundle.rs`|`82cafc33ed79124237b472c76f77311c94b0cbedff781e361932c3d9f2990415`|
|`crates/packaging/src/raw_image.rs`|`a6ed2d582cbde83797bff03c5fa903b76245a88afc93fb1a9e62af12a24780c0`|
|`crates/hivebase/src/boot_store.rs`|`8d8e61d148d4f6fbdef5d716277f9b1bccb612f4f3aedbee00f3608b02deac85`|
|`crates/hivebase/src/raw_boot.rs`|`093e01cf452792579057a903a6279430865421079c437e9a27827d5cd658a1e1`|
|`crates/hivebase/src/formal_start.rs`|`467c6bb86965b83d8444d9c38198c11651e520123da30f14fe31b82577c2ca0f`|
|`crates/sos-kernel/src/boot_generation.rs`|`93a869bba92c0b178baafe52b40104c497c91f3cf54d8e7dffeec39fdf5d780f`|
|`crates/sos-kernel/src/boot_generation_ledger.rs`|`e5ee533089256e5d770497428dd3e2fb1f9f9908798c8e4455b2709908d88bdd`|
|`crates/sos-kernel/src/formal_bootstrap.rs`|`a1ccbbb72286a3035470d391d881791ee4bb33ae12ac6b836bb3ffb9e399e748`|
|`crates/sos-kernel/src/formal_runtime.rs`|`87e0f85c54d8baaea5242ee486de31ad733c36200da4980e148d684f72d37a65`|
