# 宿主启动与存储产物逐项审计（2026-10-04）

本轮按 DEV-1、BOOT-1、RawStore offline formatter、BuildProvenance producer 边界与 umbrella tasks 2.2/2.5/4.3/5.x 核对宿主产物链。基线 `0ef15567d40902372020a7e16e9b97d14e303386`；358个物理输入在测试前冻结，包含50个库存来源、9个实际编译 fixture 与相关本地源码。34项其他工作持有的 tracked 设计改动保留原字节。收尾还从原Git基线补取2份machine source与5份shared fixture，逐份与当前文件全等；它们不冒充逐命令358项物理快照。

**确认一项 P2 实现问题：standalone RawStore CLI 的非 ASCII store-id 可导致 panic。** 新建 [raw-store-cli-input-validation](../../raw-store-cli-input-validation/proposal.md)，4项任务全部未勾选。另将构建指南两处当前投影漂移补入已有 [phase-current-evidence-reconciliation](../../phase-current-evidence-reconciliation/proposal.md)，仍为3项未实施任务。没有修改 OS、工具实现、权威接口正文或原实施任务。

## 契约与覆盖来源

- [RawStore v1.1](../../../../docs/interfaces/storage-formats/raw-store-v1.1.md) §8/9：canonical generation-1 formatter、完整物理回读、未发布新文件、sync/no-clobber，host成功不是runtime mount receipt。
- [BuildProvenance v1.1](../../../../docs/interfaces/storage-formats/build-provenance-v1.1.md) §4、[BootBundle v1.1](../../../../docs/interfaces/storage-formats/boot-bundle-v1.1.md) §2.6：root三文件/kernel pair的no-clobber和失败撤回，跨文件事务不在契约内。
- [D125](../../../../docs/decisions/D125-machine-generation-manifest.md) 持久发布段：hard link 后的目录sync与回滚不确定性。六根/旧API所在章节带2026-08-31等历史日期，不能将这些历史文字全部判为当前缺陷。
- [umbrella tasks](../tasks.md)、[唯一 phase 游标](../milestones/closed-world-cutover.md) §15.2.1、[原 C4 出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)：本轮仅补宿主边界，不重开已有phase，也不将host检查升级为guest或C5证据。
- 既有 [Boot ELF E23](20261003-boot-elf.md) 仅静态核对CLI撤回；[Package catalog](20261003-package-catalog.md)、[persistent RawStore](20261003-persistent-raw-store.md) 已持有内容/准入/journal/runtime门。本轮不重复签发这些结论。

Atlas按project(open)和scoped查询使用；AtomicNewFile的缓存行号、返回型以及parse_store_id的行号已有偏差，只作定位，以下条件、行号及测试声明均以冻结物理源码为准。

## 原执行与逐项对账

8条原命令均为 `rustup run stable cargo test --locked --offline -p packaging ...`，默认feature、专属target、关闭incremental/debug。按原模块/target实际运行：

| 原 target / filter | passed | 证据边界 |
|---|---:|---|
| lib `atomic_file::tests::` | 1 | 相对输出parent helper |
| lib `raw_image::tests::` | 5 | 签名header、布局/normal suffix、预检失败和错误映射 |
| lib `raw_store_image::tests::` | 5 | geometry、fanout、真实formatter回读和错误映射 |
| lib `bootstrap_provision::tests::` | 1 | fragment/index多页与空对象 |
| bin `build-system-root-artifact` | 8 | 参数与五种root契约 |
| bin `build-c3-profile-source` | 3 | 当前十一根参数集合 |
| bin `build-c3-raw-image` | 4 | 当前十一根输入及artifact错误先于key/output |
| bin `provision-raw-store` | 1 | 原ASCII store-id用例 |

合计 **28个qualified测试通过，0 failed/ignored/zero-match**；两个模块有同名publish-error测试，bare fn名字为27，不能按bare名字去重。第9条命令仅build两个原CLI，RC0，不计测试。每条命令前后358输入/34 foreign哈希全等；root独立从完整stdout重算名字、数量并对照冻结的`#[test]`与fn行号。

原 `AtomicNewFile` 文件以 `#[path]` 编入无依赖host观察器；6项真实文件系统观察通过：完整bytes/长度与临时清理、未发布Drop、检查后出现的竞争输出保持不变、预存在输出保持不变、预存在PID临时文件保持不变、缺父目录不生成输出。另9项原CLI观察：3种64字节UTF-8输入实际panic101；6项ASCII/对齐字符/root parser对照为原结构化错误。15条观察单独计数，不计入原测试或修复后通过。

raw_image原测试会从源码固定seed生成PKCS#8测试fixture，并在独占临时目录中写入、读取、删除。没有读取外部可信私钥、创建新的可信key或重建正式签名链；测试通过不能外推到当前十一根raw/QEMU。

| 项 | task / spec不变量 | 当前源码、原证据与结论 |
|---|---|---|
| AP01 | DEV-1/BOOT-1：同一machine来源 | `raw_image.rs:104–130`只收opaque `BootBundleAssembly`，重绑无参manifest和有限image bytes；公开面没有任意bundle/manifest输入。构造/authority仍由原assembly owner持有。 |
| AP02 | BOOT-1：bundle身份与slot容量 | `:144–166`核manifest、geometry、完整bundle digest、shared解析、exact generation与checked header+bundle容量；随后签名并由原authenticator/payload verifier回读。原5项测试只覆盖各自fixture，不是完整current producer proof。 |
| AP03 | D125：key/output的先后边界 | `:168–228`先准备未发布normal临时suffix，再读取boot key、核trusted roster及provenance角色冲突；最终raw临时文件到`:251`才创建。normal私有临时文件与最终输出必须区分，不能声称key读取前完全没有host临时文件。 |
| AP04 | BOOT-1：控制页/slot初态 | `:230–249`独立record generation、physical slot generation与bundle generation；A为last_good，B/control备份初始零，candidate/in_flight空。原布局测试回读身份及inactive区域；无candidate切换或恢复新证据。 |
| AP05 | RawStore/BOOT-1：几何完整有界 | `raw_image` geometry核logical-block alignment、protected范围覆盖及normal起点；公开writer还要求当前唯一有限image bytes。小型私有fixture允许的geometry不能解释为公开无限构建入口。 |
| AP06 | DEV-1：只持有自己的未发布文件 | `atomic_file.rs:23–42`对最终路径预检后以`create_new`打开同目录PID临时名，先构造Drop guard再set_len。预存在临时文件实际保持原bytes；碰撞错误不是静默复用或覆盖。 |
| AP07 | D125：no-clobber线性点 | `:49–56`的hard_link才是最终无覆盖门，exists预检不是并发保证。观察在create后写入竞争输出，publish返回OutputAlreadyExists，竞争bytes不变、自己的临时名移除。 |
| AP08 | D125：文件与父目录同步 | 原file先sync_all，成功hard_link后sync_directory；相对路径空parent导出`.`。原helper测试核路径，真实观察执行绝对输出的file/目录sync；没有将helper测试写成相对目录掉电验证。 |
| AP09 | D125：回滚失败保持不确定 | `:59–79`只有unlink与补偿directory sync均成功才返回普通Io；unlink失败仍尝试sync并返回PublishIndeterminate。raw image与raw-store的原测试只构造enum核mapping，不是实际filesystem故障注入或持久化证明。 |
| AP10 | DEV-1：清理的实际保证 | 未发布Drop尝试移除自己的temporary，成功publish在目录sync后best-effort移除别名。实际abort/冲突/成功三类观察正常；没有tmp删除再次directory sync的契约，也未凭忽略unlink错误另立掉电缺陷。 |
| AP11 | Package catalog：内容先于normal输出 | `bootstrap_provision::prepare_image`先核catalog binding、所有包内容/provenance与当前policy，再形成records/objects。离线输入不能替代runtime当前trust或grant；该联合准入沿原catalog审计owner。 |
| AP12 | RawStore/Package：fragment与index唯一映射 | `bootstrap_provision.rs:140–193`分块原objects，多index页反向链接，逐chunk核索引/proof；原多页/空对象测试通过。空对象走原零fragment表示，不新增第二payload格式。 |
| AP13 | RawStore：canonical seed与domain分工 | `raw_store_image`预检非空objects、单对象上限、严格hash/id/ref顺序、目标存在；Package domain是offline authoring selector。BTreeMap避免重复对象与冲突revision ref，没有runtime credential或授权fact。 |
| AP14 | RawStore：事务写入/anchor线性点 | `raw_store_seed::write_plan`逐页writeset与transaction→file sync→inactive anchor→file sync；每轮变更从原mount/intents/COW获得plan。这里静态核对实际writer，不新增页级故障矩阵或device Flush证据。 |
| AP15 | BOOT-1：normal suffix不越protected区 | 原writer从manifest normal起点复制exact staged长度并核expected end，然后发布whole image。96MiB私有fixture逐字节对照normal预置图像、inactive slot及受保护区；这是fixture布局/复制证据，不是当前正式十一根签名运行。 |
| AP16 | RawStore §8：初始几何与身份 | standalone库先检查RawStoreGeometry/非零store-id/layout再创建AtomicNewFile；原invalid geometry/id测试拒绝且无最终输出。CLI的ASCII全零接受仍交给库非零门，不能为修复字符串问题移动身份策略。 |
| AP17 | RawStore §8：allocation tree与charge | formatter按41-leaf/49-internal fanout核tree可容纳、offset/live pages/header digest及完整charge；原边界和单/多leaf fixtures通过。未执行极端容量/OOM，不把有限几何推导改成新host resource-budget项目。 |
| AP18 | RawStore §8：同一parser/walker回读 | `verify_formatter_file`核exact file size、Anchor A/B、reserved prefix、id/capacity，走完整allocation/tree/header/physical formatter closure；坏reserved/B原用例拒绝。Open plan的render/promote只是纯host一致性检查，初始formatter磁盘仍Closed，不是runtime Ready。 |
| AP19 | DEV-1：kernel pair输出与后续失败 | `build-kernel-artifact`先验ELF/policy，两个路径distinct；逐文件create_new+write_all+sync_all，第二文件失败尝试撤回第一。此条为静态核对，未执行该CLI的成功正式ELF、unlink故障或跨文件掉电。契约不提供multi-file transaction。 |
| AP20 | BuildProvenance §4：root三文件 | `build-system-root-artifact.rs:28–103/:391`先核pairwise distinct，再构建完整原artifact，plan/image/provenance逐文件写、sync、失败尝试撤回；8项原参数/契约测试通过。digest parser在byte slice上逐nibble，UTF-8对照正常拒绝，不跟随本项改造。 |
| AP21 | DEV-1/BOOT-1：profile与raw入口封闭 | 两个C3命名CLI实际接受当前十一根complete inputs；profile通过原C4 checker/emitter写stdout并flush，raw用同一roots+kernel→assemble_c4_boot_bundle→write_machine_raw_image。3+4原测试通过；stdout重定向由caller持有，不声称单一AtomicNewFile事务。 |
| AP22 | CLI拒绝：64_HEX_DIGITS | **P2。** `provision-raw-store.rs:72–79`先以字节len64检查再切`str`，三/四字节边界样本均panic101；短/非法ASCII与对齐双字节输入正常退出2。新立项仅修原byte parser和必要回归，当前源码仍未修改。 |
| AP23 | DEV-1：当前selector投影 | **文档漂移。** 无日期build-and-toolchain行70只列PM/MM/block；原root selector有rng/raw-store，8项原测试分别核对应entry/Ready/DMA/bulk形态。沿已有phase同步项补范围，不新增selector、root或协议。 |
| AP24 | phase与历史：不能混用当前证据 | **文档漂移。** 无日期指南90–103仍六根/kernel24/25/未执行签名QEMU；当前CLI十一根，shared C4 layout为44/45，原C4已达出口。指南沿同项同步。D125旧六根/旧API位于明确日期章节，保留历史；没有据此重写决策或重新执行guest验收。 |
| AP25 | DEV-1：原日志/声明/输入可复核 | 28 qualified pass/27 bare fn，15观察另计，1条build不计测试；每条前后358 SHA全等。收尾literal include/path核对补取7份原Git基线输入，machine source在初始完整dirty set中未改、当前与原commit全等；该组不列入逐命令物理快照。root首版checker把nested snapshot record误当SHA字符串而失败，初版与修正记录保全；修正只读取原字段，未重跑测试或修改结果。 |
| AP26 | C5/NATIVE-1/TERM-1：用户闭包仍独立 | 当前phase为C3/C4 EXIT、C5 DESIGN HANDOFF READY/APPLY NOT EXECUTED。宿主产物、root Ready、offline Package seed不能代签trusted login、shell、normal workspace、实际/app与/deps装配/执行。本轮不实施C5或更改任何原任务完成状态。 |

## 结论与可复核边界

F1在参数解析期崩溃，没有生成镜像、读取外部私钥或运行guest；正常ASCII构建路径未被该观察否定。F2只扩展已有当前状态同步提案，构建指南与历史D125正文原字节保持不变。新旧项目共7项修复任务均未勾选。

完整输入、原runner/stdout/stderr、物理测试库存、15项观察器源码/日志、独立核对、严格校验、出版记录和缓存清理见[证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/artifact-publication-20261004/manifest.json)。只读[verify.py](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/artifact-publication-20261004/verify.py)可验证冻结证据；`--current`另核当前owned文档、无变更源码/foreign及已清理的专属缓存。未注入file/directory sync、unlink失败或真实掉电；没有重新执行formal gate、cross ELF、QEMU、登录、shell和普通应用。

出版准备另有两次工具脚本错误（不存在的README锚点、复用严格结果时的局部变量名），均在导航改写/暂存前中止；初版与修正记录保全，修正只选实际锚点和读取已保存RC，没有重跑测试或严格命令，不属于OS失败。
