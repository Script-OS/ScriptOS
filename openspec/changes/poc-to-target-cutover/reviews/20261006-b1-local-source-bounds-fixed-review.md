# B1 canonical 双 bundle source 范围：固定输入审计

固定产品提交 `71b5f02e51bdc28bf87ce91f0d8daf65848d203a`，父提交 `8d9cde251a57b00073f21d0a31f97618c811d4d9`。原 sealed parent 的 SYSTEM/normal 范围派生通过代码审查、独立 host 复验和 RV64 库构建。没有确认需要另行修复的新产品缺陷。Root 没有修改产品实现，B1 2.2、2.3、2.5 保持开放。

本片交付是两份 canonical placement facts。它没有交付 VM-local loan、真实 M1 G-stage map、local terminal 或 parent release。后续消费者沿原 OpenSpec B1 实施；不新建第二 owner，也不把现有未交付项重复立项。

## 逐项核对 task 和 spec

| 原要求 | 固定实现与周边审查 | 验收范围 |
|---|---|---|
| B1 2.3；source §1/§4：只从唯一 authenticated immutable parent 取得两侧本地范围 | `BootSourceReservation::m1_local_aperture_backings:668` 先调用原 sealed authority/FrameLedger backing gate，再核 view 的完整 parent pointer 与 length 同源。`M1BootSourceBufferSeal::local_aperture_backings:774` 核 stored source epoch，从原 seal 的 policy/outer digest 重parse | helper 与 production wrapper host 路径通过。同值 foreign copy 拒绝；wrapper 的批准前置继承原 seal，helper 自身不是 machine authentication |
| source §1/§4：SYSTEM 不可看到 header，normal 不可与 SYSTEM 重叠 | 从 parser 实际 subslice 以 checked pointer subtraction 推导 offset；SYSTEM 起点固定4096，normal 起点固定为 SYSTEM rounded end，normal exact end须等于 parent visible。M1BootSourceView 的私有字段只由 canonical parser 产生 | 实际 host backing 上的范围/内容/相邻边界检查通过。未发布 VM map，不能声称实际 guest 隔离已验收 |
| D123/source §1：source 映射尾页清零，decoder仅消费 exact visible bytes | checked 4KiB roundup，window非零且≤原64MiB单bundle上限；exact end≤parent visible、rounded end≤parent rounded backing，HPA checked加offset。SYSTEM尾部由 parser 核 inter-bundle zero padding；normal尾部来自原 prepare_source 的全 backing scrub，bytes_mut只暴露 visible，seal永久撤除可写API | 新增 unit 核两侧非页整齐长度和全部尾页零字节；static bounds 审查通过。未新生成极限长度 approved 双kernel工件 |
| B1 2.3：父 source 物理 owner 唯一，派生范围不得额外分配/借用/提前释放 | helper只是 `&self` 派生原 BootSourceApertureBacking 两项，固定SYSTEM/normal顺序并继承同一parent epoch，不修改FrameLedger或source state。原 parent与quiesce receipt留在M1 seal/原 source authority | repeat、stale authority拒绝、零字节/ledger副作用及parent Drop quarantine通过；两项copyable facts不是release authority |
| source §4：完整 VM/workspace/attempt/source/local identity | 返回值仅有parent epoch、HPA、window、visible。VM kind/workspace/local digest等完整身份须由后续原 local loan owner 保存和核对，数组顺序与同parent epoch不能替代身份 | 未完成；本片没有mint loan、local fence ack、Frozen/Failed或parent terminal |
| source §4：success/rollback/Unused abort、双方终态之后才释放parent | 当前原M1Sealed仍拒绝v1 lease/presentation/whole-source terminal；派生没有改变Unused/Borrowed/Closed | 未完成，继续原B1。同parent epoch/window length不足以接受另一VM closure |
| B1 2.2/2.3/2.5：完整producer、双kernel/private handoff、grants、Ready、seed failure及acceptance | 本片只增加原reservation helper和seal wrapper及一项unit test，没有M1 raw_boot/实际VM启动消费者 | 三项保持未勾选；不作为启动、登录、shell、普通应用或 `/app`/`/deps` 验收 |

周边审查覆盖 shared canonical parser 的原 private view fields、SYSTEM offset、normal alignment、exact source end、outer/local digest与zero padding，原 reservation Prepared→Sealed、epoch/extent/visible匹配、typed FrameLedger ownership、scrub/Drop/quarantine，以及原 authenticated seal constructor、current M1 retain与拒绝v1 gate。physical placement与lifetime authority各自仍由原owner约束，没有新增兼容入口。

parent allocation仍以原M1格式上限和2MiB extent取整；单bundle映射仍≤64MiB并按4KiB取整。这是完整parent容量和VM-local范围两个不同限制。先前4KiB mapper的32个L0、最坏175页/原512页预算未变化，本片未增加页表或提高预算。

## 独立复验

Root 从固定Git取得264份输入，共8,226,441B，逐路径核blob/mode/长度/SHA256。peer的132份repository compiler inputs共4794365B也逐项等于本提交。standalone local-source-host只替换原repository绝对前缀为冻结目录，Cargo.lock不变；Cargo.toml、lock、src/lib.rs和ORIGIN.md全部保留。

| Root 命令 | 结果 |
|---|---|
| stable cargo test --locked --offline，host c4-memory-import，--lib -- --test-threads=1 | 142 passed / 0 failed / 0 ignored |
| 同host默认features（manifest default为空），--lib -- --test-threads=1 | 128 passed / 0 failed / 0 ignored |
| 原HiveBase cargo build --locked --offline --release --lib，formal-boot,c4-memory-import，riscv64gc-unknown-none-elf | RC0 |
| 原HiveBase cargo check --locked --offline --lib，默认features，riscv64gc-unknown-none-elf | RC0 |

共270次执行、143个不同测试，共同名称去重。新增仓库unit是 `canonical_m1_local_backings_use_exact_parent_slices_without_lending_or_releasing`，因此distinct比前一片增加一项；新增wrapper断言位于原integrated test，不再计为新test。原13个private handoff、source/control/ledger等继续回归。

新增unit使用真实host aligned parent allocation和原reservation/FrameLedger，但bundle是canonical codec fixture，没有已批准kernel工件。它检查Prepared拒绝、foreign同值view拒绝、实际prefix与SYSTEM/normal边界、非页整齐visible和zero tail、repeat不claim、stale authority不修改字节或ledger，随后Drop仍quarantine、不提前free。最后测试拆除隔离ledger并dealloc host RAM，只是测试机器teardown，不是合法runtime parent release。

原generated integrated test沿scripted原reader的WRITE/FLUSH/read/poll/copy/retire/quiesce，使用签名synthetic9/4 source与有效synthetic approved kernel pairs进入production M1 seal。新增断言核wrapper的SYSTEM HPA、两侧visible、rounded边界、exact normal末尾、同一epoch及repeat全等；wrong owner retain返回原seal，correct owner retain后派生结果不变。原v1 APIs仍拒绝，parent Drop不归还free pool。该测试没有发布M1 mapping或借用，也没有本地成功/rollback终态。

原boot-store、boot-block、reservation、FrameLedger、frames、platform、workspace_memory、private aperture直接编译固定模块。三个boot_kernel类型仅host shape stubs，没有native allocator/prepare/finalize/entry；mapper使用aligned PTE数组和synthetic HPA，host hfence为空操作。实际native方法只经RV64库编译。本轮不证明真实disk持久性、DMA/TLB、硬件fence、完整machine producer、双guest、resources freeze或QEMU。

受控stable1.98.1、offline/locked、incremental=0、jobs=2、host test stack64MiB，清除继承SCRIPTOS/flags/wrapper/profile配置。TMPDIR和Cargo target均Root独占。四条Root命令RC0，没有本轮Root Cargo失败；peer归档本片也无失败Cargo run。peer初轮和final日志分别保留，最终270 executions只从两final名字集合与Root复验计数。

## 输入证据与审计过程

Root实际保留90份raw `.d`，回读104份repository compiler inputs、251份external hash-only、1份generated host lib；target-generated=0、unresolved=0。src/lib.rs按实际m1_local_source_host depfile owner解析，两个host test binaries、RV64 rlib和rustc共4项仅记录hash。264个selected inputs、132个peer joins和104个Root实际compiler joins是不同集合；external没有全部vendoring，不宣称hermetic。

Atlas初次symbol lookup未发现新方法；focused search在reservation文件定位到helper，但m1.rs已有结构index跳过fresh extraction而未返回新wrapper。该结构索引不是固定代码不存在的证据；本轮以实际fixed Git bytes和直接调用位置核对，未做whole-repo indexing。WIP盘点与固定验收分开保留。Luna固定元数据QA的14项全部通过。首轮将host-tests命令种类误认成另一label，并以“does not prove”精确匹配ORIGIN中的“do not prove”，导致两项checker误报；修正oracle后通过，首轮JSON及说明保留。没有重复Cargo或修改产品，不把WIP hash稳定当成固定交付。

## 原 B1 的下一步

借用须在原父owner内绑定 `(attempt, slot generation, source epoch, outer digest, VM kind, workspace, local offset, local bytes, local digest)`，不能让相同epoch/长度的另一个VM回执关闭本侧。local成功提交须联合本侧aperture revoke/fence、Bound→Frozen和exact local ack；rollback联合本地cleanup proof、typed rollback ack和Failed。尚Unused的normal由整代attempt abort关闭，不伪造kernel回执。父释放只在双方合法终态、全部reader/DMA关闭后进行，retry查询同一outcome，SYSTEM PM不等待父释放。

retained-parent device cutover事实、M1 native kernel/private handoff/raw_boot、完整producer、双VM资源freeze、grants/seed failure/Ready、durable acceptance和guest继续沿原task验收。它们尚未完成；整个OS审计以及启动后登录、shell、普通 `/app`、`/deps`运行目标仍为active。

## 归档与磁盘清理

[固定证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-local-source-bounds-fixed-20261006.tar.gz)：3,420,254B，SHA256 `936134402febe75c1346ad9b7236e0f68f56ccce9d010238f2f3133c09fd3b3a`；665个普通成员，664个indexed payload，共16,180,129B。每项长度/hash与scratch逐字节回读通过；pre-cleanup和加入cleanup receipt后的final archive分别保留identity。

独立QA和durable archive通过后，只删除Root独占 `/tmp/scriptos-root-b1-local-source-bounds-review-20261006-71b5f02e51bd`（canonical `/private/tmp/...`）。删除前逐inode核1044份文件，logical 219,444,282B、allocated 222,347,264B，其中Cargo logical 211,178,233B；保留scratch源码/日志/收据，不清理foreign target、不读取私钥。final report/QA/publication作为固定tar之外的后续控制元数据保留。
