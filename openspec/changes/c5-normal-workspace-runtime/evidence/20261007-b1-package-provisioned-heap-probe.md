# B1 当前机器 Catalog 的原 producer 读回与 NativeHeap 测量

## 本片范围

基于 `1dad028cec221f5986a96ca2078d64fcb69475c8`，补齐原 `2.3-resource-startup` 的当前完整 Catalog 有限输入测量。新增 host test 使用机器原 Catalog、原两份已签名 package、原完整 provenance policy，调用公开 `bootstrap_provision::build_image`，从实际生成的 RawStore 文件重新挂载、读回，再交给原 Package adapter 与 NativeHeap。

这次输入是当前机器的 268B Catalog、两 actions、两 forest nodes。旧146B consumer/单 key/非空 Published 历史探针保留；本片实际 fresh image 的 Package journal head 不存在，不能将两次测试说成同一镜像的非空历史启动。

当前机器文件仍是已有 single-kernel profile。这里沿其 canonical Catalog/package/policy 和 Normal namespace producer 取得真实记录身份，尚未闭合 M1 唯一9/4 provisioning、完整 protected image、实际RV64/Block IPC/MM Installed/Ready。资源上限、产品 allocator/verifier 和两个必要下界 helper 均未修改。

## 实际 producer 与读回

1. 原 `qemu_virt_m1_c3::manifest()` 提供独立 CatalogBinding、store `69…69`、provenance epoch1及完整两 key roster。两份原 attestation 的 epoch也是1。policy preimage为144B；旧单 key helper是80B，不能复用其 PackageRecord ID。
2. 原公开 `build_image` 消费 current consumer/provider1 manifests、objects和attestations。Normal容量沿原 whole-machine writer的公式：96MiB减受保护prefix/slots，得到32505856B（31MiB），logical block512B。调用内部仍是原 `prepare_image`、catalog import、record encoder/native check和Package-domain seeded writer。
3. 挂载实际文件要求初始Open；原 `plan_boot_session` 返回RecoverOpen。写write-set/transaction后 `sync_all`，写inactive anchor后再次 `sync_all`。丢弃原admitted owner及proposal，重新 `mount` 持久化字节，得到RecoveredOpen。
4. 重新挂载的anchor20、session2、clean0、unclean1；actual physical closure为live40页、charged152页/622592B。DescribeSession的所有字段按原RawStore service projection由这个anchor、geometry和physical closure构造。
5. 原Ref verifier证实Package journal head缺失。完整object-tree walk逐个校验Package claim sequence1、header与tree identity，再用 `RawStoreObjectRecordVerifier` 消费全部payload并 `finish`。Catalog从独立binding的object ID读取、逐字节比对并检查binding；每个forest revision从原Ref tree取得实际winner record ID和sequence。record解析后核原完整policy bytes，并沿原mapping验证实际objects、attestations及native profile。
6. Package response脚本只取这些实际读回的Ref及raw对象字节。原 `recover_with → bind_published_catalog_with → verify_history_records_with → verify_winner_records_with` 使用该session和两个winner；没有用测试encoder重新造record身份。

| 原对象 | 实际身份/值 |
|---|---|
| Catalog SHA-256，268B | `6771b8f3b91bf3e650e694aff05d04181471fa923f6744e1612ffec0d6393045` |
| Catalog Raw ID | `78b15a8d1966de07f69eac15a74a73f042baf545f2abff3cb5042f3cef4e5a78` |
| Catalog commitment | `0592996ba2489ee1d112d7da8caa4bcf36cc3e3668df6076595de132208e0096` |
| 完整policy Blake3，144B | `f52ddbf96c3df9410a3bb5d48760805c2747b1dfe31056473628af757d13e567` |
| Fresh Open image Blake3 | `2ac0a914d2518cd0b97f3a230515dc2de1750826343f96271ec52946ad2c2b1b` |
| 持久RecoverOpen image Blake3 | `fdc6e09e05976b9969667959de541289415ebce2ba139e278bf5ff6a73438502` |

| forest顺序 | PackageRevision | 原producer winner Record Raw ID | 字节 | Ref sequence |
|---|---|---|---:|---:|
| consumer | `8ce9031a71cd610f69cf57aff972af8e3cab895238d5b1bbb735ca2ded623588` | `de6f69351775ecca548b35816315b4fce5a2e72804d27bd62bb895549f67537b` | 2216 | 18 |
| provider1 | `e4b33a74b16cd45fd5b77da0fe4756c5e76c755a8afbac350b90cee01d24f37d` | `0342086ca102f3a045c21d6fc1472da50cf3cedaf190433066a6669b6047409c` | 1592 | 19 |

最终stable、nightly和单因子causal的fresh/recovered image、policy、session、全部raw object ID/length及winner/Ref输出逐行全等。测试自有唯一临时目录在正常结束和assertion unwind时删除；归档保留产生/读回代码、实际可执行文件、原输出及这些digest，不保留31MiB临时镜像文件。独立review可直接执行保全binary再次生成并核读回。

## Package adapter 的 NativeHeap 测量

原producer、host文件mount/读回和脚本准备在Native scope外。scope只覆盖Package Entry顺序：Catalog分配 → 实际empty journal恢复 → Catalog绑定 → record156000B/mapping65536B scratch分配 → 历史验证 → forest顺序两winner当前信任/native检查 → scratch dealloc → Catalog保留 → 测试释放Catalog。

复用上一片的真实 `NativeHeap`、`mem::Heap`、bootstrap frontend及原MM typed fake。Raw/MM callback的Pause排除host脚本记账；真实Package内部Vec/parser临时分配走Native，不允许失败回退System。scope独占借用、panic payload销毁及零live/failure检查未改。数值断言在复制统计值并reset allocator context后执行。

stable与固定nightly最终结果一致：

| 阶段 | live | requested当前/峰值 | allocated当前/峰值 | confirmed backing/峰值 | Native allocations |
|---|---:|---:|---:|---:|---:|
| 显式三块缓冲 | 3 | 221804 / 221804 | 262528 / 262528 | 327680 / 327680 | 3 |
| empty历史完成 | 3 | 221804 / 221804 | 262528 / 262528 | 327680 / 327680 | 3 |
| 两winner完成 | 3 | 221804 / 244507 | 262528 / 289792 | 983040 / 983040 | 53 |
| scratch已dealloc，Catalog保留 | 1 | 268 / 244507 | 384 / 289792 | 983040 / 983040 | 53 |
| 测试末尾Catalog已dealloc | 0 | 0 / 244507 | 0 / 289792 | 983040 / 983040 | 53 |

所有failure为0。原32×64KiB arena Reserve512个4KiB payload页；本成功路径确认15个64KiB allocator页，即240个4KiB MM页，MM fake的Commit range总量与之相等。请求字节峰值不是backing峰值；临时对象释放后原sizeclass empty-retained backing仍保留。没有Decommit/Release，因此末行不证明MM charge/物理页退款。

完整当前两winner并未进一步增加上一片consumer的240页confirmed峰值；这只绑定此次输入、顺序、host目标和工具链。Manifest结构/count/Record长度上界不能证明全部Content/NativeElf payload和parser分配的批准上界，不能将此结果当作最大输入预算或实际9/4联合峰值。

## 最终控制与源码

最终 `source-final-v2` / `source-causal-v2` 各659输入，执行前后核bytes/SHA-256。live两项owned Rust与final-v2逐字节一致。probe-v1为首次测量；final-v1加入精确断言、digest/inventory输出；final-v2仅去除末尾一个rustfmt要求删除的空行。保留全部实际编译/执行历史。

| 实际执行 | 结果 |
|---|---|
| final-stable-v2 exact probe | RC0，1 pass |
| final-nightly-v2 exact probe | RC0，1 pass |
| 两工具链最终service lib | 各RC0，269 pass/0 fail/0 ignored |
| causal-nightly-v2 compile | RC0，actual artifact fresh=false |
| causal-nightly-v2 exact probe | RC101，Native allocations `3 != 53` |

causal只在当前两winner验证外加Pause/drop，原producer/实际读回、显式Native buffers、empty history与verifier成功返回不变。其checked backing退到327680B/80MM页，恰好缺失Native内部临时分配；原精确断言拒绝该绕过。没有SIGABRT。上一片原NativeHeap lifecycle、Native panic payload及同线程复入控制保持原source与实际binary身份，本片不重复将它们声称为新MM Installed证明。

工具链为stable Rust1.98.1及项目固定nightly-2026-07-20 Rust1.99.0-nightly，保存原 `rustc -Vv` / `cargo -V`；三binary均aarch64-apple-darwin host/debug，没有RV64执行。Cargo locked/offline、raw stdout/stderr、actual executable/fresh metadata、source manifests、最后target的`.d`/fingerprint metadata和runner保全；没有完整hermetic process-read trace。

| 最终实际binary | 字节 | SHA-256 |
|---|---:|---|
| stable service lib | 15443544 | `bf885e5b5982d6bfc4d0797b29cb84c07f928ea277379031e2c4aca45a195cdf` |
| pinned-nightly service lib | 15444088 | `173eaed30b3536e2e7432e3b37fc909862c044f43e0120d9bc001c50af44169b` |
| single-factor causal | 15444264 | `6038a4d9d31bd125557ce1fd37a80b1b6168243c57f4b6a783348344b8a44336` |

## 审阅与后续

Luna仅做静态读审，未运行Cargo/程序或改repo。报告SHA-256 `50f06afd28a11fe0b95bdfd05b824ae519c36f3a1dde70e2cbdc9cef51bd91b8`，未发现producer、Catalog/record/Ref/mapping、session或allocator scope的身份错位。原RawStore bin的private session projection与测试逐字段镜像，当前一致；本片未新增production共享实体来消除这处测试耦合。

独立review NoCargo实际重跑最终stable RC0、pinned-nightly RC0和same-final causal RC101，精确断言`3 != 53`；没有重跑整个269项suite。其三次source各659/659与原冻结树全等；三次实际执行时各1355保全文件前后0drift，补入实际final-v2.py runner后1356项另独立读回0drift；实际binary hash不变，全部producer身份标记三次全等。Root再次独立读回该receipt与两source树；receipt19099B，SHA-256 `55c87695fcfaf0719491e5972880d4bc2d95345ba94a0683e850c8e48327c45f`，原始输出、retention manifest及single-factor diff归档。另保留review先前实际probe-v1 RC0控制。 归档receipt的计数字段为1356，包含后补runner；执行时1355与后续1356的区分见review的root-retained-readback-v2.json（474B，SHA-256 `c25de23115ff78482a893bc91bdc1d6c36c33f7b927f73e5e25e843ba5b77851`）。本勘误保留原归档字节。

清理仅删除本片 `/tmp/scriptos-b1-package-machine-heap-target-20261007`：931文件、398333111逻辑字节（约380MiB）。删除前已逐项验证before-cleanup归档3879 payload，7397300B、SHA-256 `2b9a0d42b5cf0fde5419b5e08cdd2c2b65c63fdaf52807132f84366c5acf1f5c`；E/T inode无交集。删除后target不存在、原归档payload全未变。已有repo target、review证据及foreign文档WIP保留。最终归档进一步含独立review和清理receipt。

原 `2.3-resource-startup`、2.2/2.3/2.5继续开放：获批准最大输入/object与parser边界、实际MM close/fence/scrub/recycle退款、Assembler Ready前Decommit/Release、原9/4制品及workspace/physical/arena联合预算、ordinary余量、唯一provisioning/actual kernel pair/full source和双guest均未由本host片替代。host `File::sync_all`与Package fake不证明生产Block IPC或guest权限路径。

最终[归档](20261007-b1-package-provisioned-heap-probe.tar.xz)7421096B，SHA-256 `414f4d551e871ca4898094f7da84378bb8e32659ffb26e43181a9b5495c60adb`；3894 payload，1264 regular、2630内部hardlink，全部逐项核bytes/hash且无外部链接。index SHA-256 `a3142a02bc4e8ddc3c735ef4fd67b8c677f9fe2fa9fcd00ecc199510f28e0935`。原Rust rustfmt、OpenSpec strict与限定diff check均RC0。
