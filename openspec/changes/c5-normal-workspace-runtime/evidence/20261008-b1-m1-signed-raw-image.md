# B1 同最终 Manifest 的签名 M1 raw image

2026-10-08；parent `9a0867319599fc972cfdd7a45633a68f5ce4e86e`。只关闭原 `2.2-local-compile-producer` 下的 `2.2-m1-signed-raw-image`。没有新 provisioning owner、配置、codec、预算或兼容路径。

## 原组件与同一输入

原 `assemble-source` 已批准完整 SYSTEM9/NORMAL4 source 和 post-ELF typed Manifest。它现在把同一 Manifest/source/sequence、独立外部 boot key、原268B Catalog与两 ordinary packages交给 `write_m1_raw_image`。唯一 driver 要求外部 boot key 路径，沿原 bindings核所有 assembled 输出和后置 HS 编译，最终 receipt包括实际 raw image的路径、有限长度与SHA。顺序仍为kernel→最终Manifest/source→HS；raw image先作为离线制品发布，完成driver再联合绑定HS，不声称整台机器的事务式发布。

新writer先 `validate`/strict M1 kind/geometry，再按 semantic `SystemPackage` row核原provisioner domain。M1 source policy、machine boot roster、CatalogBinding和provenance policy全取同Manifest。原 `prepare_m1_signed_slot`验证完整source并认证签名，返回exact identity。正常区仍走原 `bootstrap_provision::prepare_image`，完整核Catalog/packages/current policy，再按同Manifest偏移和exact长度复制到outer staged image。实际staged header/source重新认证并逐字相等，actual control按同policy选择并核初始state/第二页零/有限image length，最后只调用原 `AtomicNewFile`一次publish。

初始状态明确为slot0、physical generation1、record generation1，Candidate为helper返回的exact identity，LastGood=None、InFlight=None、attempts0、last boot attempt0。第二control页与slot1保持invalid zero。D123健康门尚未运行，因此不预写LastGood。早期未编译计划/草稿曾沿C3习惯提议LastGood，当前Candidate-only决策与原M1测试/consumer语义已联合核对；旧草稿和修订计划均保留。ceiling用尽且无LastGood时原consumer拒绝启动；本片没有重置attempt或实现健康晋级。

原C3 strict writer/geometry/range/错误映射保持原字节。两packages完整函数仅移入现有 `build_c3_common`，可见性和include相对深度随位置调整；原两caller消费同fixtures、同顺序。共5个existing产品文件，626编译输入中的其余621项全等，无新增产品文件。

## 实际执行

固定实际 `nightly-2026-07-20` Cargo/rustc/rustdoc、offline/locked、jobs2/incremental0和本轮两个独占targets。实际工具hash/argv/env/dep-info/源码快照/完整日志保留；每次产品或验收编译运行前后626项保持相同。

| Gate | 实际结果 |
|---|---|
| writer kind/geometry/semantic domain before-I/O控制 | 1 passed / 0 failed |
| 原packaging lib回归 | 193 passed / 0 failed / 21 ignored；ignored未执行 |
| 完整唯一Native driver | 20calls，RC0，136.850703375s |
| 同actual generated Manifest的signed image inspector v3 | 实际编译并执行RC0 |
| 原C3 relocated helper调用方 | targeted build RC0 |

完整driver实际构造13部署roots和两kernel；NORMAL PM/MM/Audit合法复用同ELF cache，不称13全部fresh。外部boot/provenance私钥只由原签名器读取，字节未进入repo、stdout或归档。actual raw image为100663296B，SHA `e49bdf1bb3baee0a03a4eb24e4e675b76282d7f9d05e935df0adacf963e19da6`；source6750400B，SHA `e868ac61c549839d8e40146258da3a2ffa2ef67f9250e1973d088257db266820`。source和generated module与E22同值是相同runtime字段的合法结果，本轮执行/签名输入分别留存。

本轮实际HS ELF960024B，SHA `7e5afaf712a0b95e739d6568fb859e061825c9ce6e75c93945ad21c268e631fc`。actual generated module173640B，SHA `fa8d5cb979a213022689f7b4617dfd1b3de860b761a2073f11fc02d656eb388e`；private inspector编译包含该canonical实际路径，实际dep-info11643B，binary5221480B，SHA `bcc8419179626fe6571ec1eb1e51ce4feb2f4e441433bdc60a9fea17b311f438`。40个非自身private锁version/source/checksum tuples全同root记录；dependency arrays按scope归一，不称完整锁record全等。

## Published image完整回读与反例

inspector按compiled Manifest读实际ranges，通过原roster/slot认证/full M1 payload/control selector；source与canonical source逐字全等，完整577128B compiled Manifest观察值、policy/source digest与actual assembled全等。fresh Candidate identity/epoch/fullpolicy/初始counter、page1零和slot1 header零均核实。11项内存反例覆盖v1slot magic、signature/source flip、wrongsequence/topology/capacity、stalecontrol epoch/digest、generation tie、both invalid，以及control identity与signed header不同。这些是原shared parser/authenticator数据控制，没有模拟设备WRITE/FLUSH。

normal实际起点68157440B（65MiB）、长度32505856B（31MiB）。直接对已发布image的suffix用原full `raw_store_mount::mount`验actual anchors/30segments/完整allocation/tree/ref/receipt/write-set closure，再逐一回读15个完整object records和claim。268B Catalog与同独立binding/forest2nodes全等；两Package records为2216B和1592B，实际business refs为18/19。原 `check_native_candidate`验证完整self/Native profile、同Manifest policy分量、两份current provenance及全部存储映射，共14次读取/54118B。记录、Catalog、完整object inventory和mount facts均留存。这是host immutable字节验证，未运行runtime custody、MM堆或guest。

normal副本仅在内存翻转一个actual payload字节，原full mount拒绝。5项真实writer失败分别为untrusted signer、modified source、wrong sequence、invalid Catalog、existing output。前四输出目录为空；第五保留原sentinel逐字不变，原normal staging临时文件全部Drop清理。没有故障注入、crash durability或未知提交恢复声明。

验收工程首次build因直接include原common模块却未声明其ed25519直接依赖RC101；添加与原packaging一致的3.0.0/pkcs8后build成功。v2执行曾把business RefCas sequence误断言为1，在full mount/全部object及claim/Catalog成功后失败；v3按原formatter1→BootSession2→15ObjectPut→key排序2RefCas独立复算anchor19与seq18/19。claim仍全为1。两失败源码/请求/日志/receipts保留，产品代码未因此改变，没有隐藏失败或重跑Native流水线。

Luna当前Native binding回读v2为220checks/0：13当前provenance独立Ed25519验签、11distinct records、13root及两kernel actual契约/产物、20calls、626输入/五文件delta和HS RV64 ET_EXEC/entry/PT_LOAD/include/dep-info核同源。Root复核实际脚本/JSON与结果。检查器此前曾把host Cargo的实际 `-p` 假设成 `--package`，随后聚合map遗漏kernel receipt；当前v1保留后一个217/1假失败。Root曾真实观察146/1的前一个版本，但Luna在收到保留指令前已经重写，原146版文件快照不可恢复；历史说明准确记录此限制，不声称原版本bytes全留存。修正仅在检查器，无产品修改或Native重跑，检查计数不是运行测试数量。

## 开放范围与磁盘保全

这里只验收离线signed M1 raw producer。原Candidate first attempt/健康持久化/LastGood晋级、完整resource/full nested stack/physical/I/O、private handoff/protected runtime publication、SYSTEM/NORMAL首次运行、MM Decommit/Release退款、Assembler Ready/Head普通launch、Audit A2–A4、B3 RPC、登录/shell/app和/app、/deps/guest仍沿原任务开放。原2.2-local-compile-producer/2.2/2.3/2.5/M1不勾选。

本轮public artifacts、actual contracts、失败与成功证据、源码快照、独立preliminary review及最终targets inventory/全部dep-info/actual HiveBase库留存。两个本轮独占targets在独立冻结审阅与真实archive逐member核验后才清理；不触碰其他线程的targets或工作区改动。最终archive/commit/push与固定checkpoint另行绑定。

## 独立审阅与最终交付

唯一冻结F为1363284B，SHA `1db24d154c9ee9be2ddc63ef020c7bd6f22c79322e23de84fb3a80b518041e0c`；原2048files/243175798逻辑字节、275目录mode、7owned保持稳定。独立Luna只进行一次完整payload bytes/SHA/mode回读，零missing/delta/extras。Root90checks/0，核当前626输入/7owned/9foreign WIP/parent/index、实际编译/include/dep-info/完整Manifest/失败源码与precise sequences，再独立从published normal image读15payload和全部14mapping reads、逐字fixture比较与两签名Ed25519验证；Root没有独立BLAKE3或另一次full mount声明。PASS/有限candidate STOP，报告4839B SHA `0545d658d7a7660f7480dcb518553059744a158631da4b7d7be35825129730e3`，完整7文件review叶与原F/保留helper归档。

最终 `20261008-b1-m1-signed-raw-image.tar.xz` 为18396692B，SHA `c661057ce81f551f68dc98e397d2f7d1f9b3245c313cb2e13affe3d38386c297`。payload2058files/244584214逻辑字节，另有423026B manifest，SHA `5c9683afd1582fa9031d048f44487edb3368877aca1897cf9026bdc01a65d579`。实际流式逐member读取核bytes/mode/SHA/完整集合，共2059members，其中740hardlinks仅指向先前regular member；验证后payload继续稳定。没有将审阅helper计作产品测试或重跑原产品gate。

实际member验收和两个target全部文件inventory匹配后，仅清理本轮checks887files/473569657B和native2470files/1445069684B，共3357files/1918639341逻辑字节；两个目录均确认absent，其他线程targets和9项foreign tracked WIP保留。最终MD只在此后追加交付并把表格自然语言改为“实际编译并执行”；Cargo `fresh=false`准确表示本次产生artifact、非缓存复用，该标记和原冻结MD都保留，没有产品变化或重跑。最终commit/push及fixed checkpoint另行绑定，完整M1开放范围不变。
