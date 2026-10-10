# B1 source 4 KiB 映射与原 G-stage owner：固定输入审计

固定产品提交 `d46cee7cc979995cca92e11da839b4824fed18e9`，父提交 `1ea2b2e25a2e24d26f84c8a934b85b9503da3d8b`。原 mapper 的 source 页粒度和新增页表 owner 前置通过代码审查、独立 host 复验和 RV64 库构建。本轮没有确认需要另行修复的新产品缺陷。B1 2.2、2.3、2.5 保持开放。

Root 没有修改产品实现。后续 canonical local capability、两 VM loan、terminal 和 parent release 继续在原 OpenSpec B1 内交付；当前 scope 不重复立项，也不把未接线 consumer 记成已修复缺陷。

## 逐项核对 task 和 spec

| 原要求 | 固定实现及审查结果 | 验收结论 |
|---|---|---|
| B1 2.3，M1 source §1/§4：VM-local bundle 的 offset 仅保证 4096B 对齐 | `boot_private_handoff.rs:92/264/299` 在原 source mapper 使用 4 KiB L0 leaf。HPA、window 要求 4 KiB 对齐；source GPA 固定从 `0xC0000000` 起，最多 64MiB。32 个 L0 可覆盖全部 16384 页，HPA offset 不会额外占用 L0 | mapper 能映射精确页范围；生产 local 范围派生尚未完成 |
| D123：私有窗口由真实页表 owner 提供，source 只读且不可执行 | `from_owned_tables:165` 检查 root/L1/32L0 的完整物理范围、对齐和互相分离；prepare 再核全部 table 与 source/control/resident backing 不重叠。source leaf 是 V/R/U/A，不含 W/X/D | 代码、alias/overflow/conflict 负向测试通过。G-stage U 仍须联合原 VS-stage U=0 branch 才是 kernel-only，不能把该位当作 VU 授权 |
| B1 2.3 资源预检：新增表必须进入原 kernel 预算和 owner | `boot_kernel.rs:460/526/1169/1287/1748` 把32页计入原 plan，原 allocation 之前执行 extent ceiling；逐页核连续 HPA，并验证全部 L0 空表。只有原 PreparedKernelExecution 生产性构造 publication target，backing 仍由原 kernel transaction 保管 | source inspection 与实际 RV64 构建通过；host 的三个 kernel record shape stubs 没有执行 native allocator/prepare/finalize/entry |
| D123：prepare 不发布，原 decision hart 在 commit 执行唯一发布 | prepare 核完整空 root branch、512项 L1、16384项 L0；commit 重验后先填 L0 和 L1、control/resident，再 release fence、写 root、hfence | 原 mapper host 路径通过；实际 release rlib 也回读到相同指令顺序。硬件 TLB 未复验 |
| D123/source §4：source close 先完整预检，撤销并 fence，保留 control/resident | `validate_live_mapping:1708` 核所有有效和 unused L1/L0。`commit_close_source:461` 再核预检身份，先清已用 source L1/L0，再 fence/hfence，最后进入 SourceClosed。closed/runtime validation 拒绝遗留 L0 | active/unused corruption 被拒绝且不部分清理；control/resident/root 保留。尚未构成 M1 local release ack 或 Bound→Frozen 联合提交 |
| owner/drop：映射撤销必须先于页表 backing 的回收 | aperture Drop 先撤 root、fence/hfence，再清 L1/L0；原 `PreparedKernelHandoff::drop:967` 先丢 aperture 再丢 device tables 和 kernel。未发布 kernel backing 沿原 scrub/release；已发布 backing 沿原 quarantine | 周边 owner 顺序审查通过；Drop 不生成合法 source closure 回执 |
| source §4：两个映射只看自己的 bundle，不能看到 parent header 或 peer | 当前生产 `BootSourceReservation::aperture_backing:635` 仍返回整份 sealed reservation 范围；M1Sealed 的旧 v1 aperture API 仍拒绝 | 未完成。synthetic HPA 的隔离测试只证明 mapper 按输入范围映射，不能证明真实 M1 slice 派生 |
| B1 2.2/2.3/2.5：真实双 kernel/producer、两侧 grants、Ready、失败清理、acceptance | 本片未接 M1 raw_boot、两 VM handoff、local loans/terminal、parent 合法释放或持久 acceptance | 继续原 B1，三项均保持未勾选；不作为启动、登录、shell、普通应用或 `/app`/`/deps` 的验收 |

周边审查覆盖 shared v1 handoff codec、M1 canonical offset/padding、原 reservation seal/whole aperture、kernel plan/extent allocation、G-stage digest、一次性 take、finalize 和显式 Drop。shared v1 codec 本来允许 source window 按 4096B 对齐；不能把旧 mapper 的 2MiB leaf 误记为 wire 的 2MiB 要求。

## 原预算没有提高

最坏页数为 root4 + kernel L1最多8 + kernel L0最多128 + device2 + private L1一页 + source L0三十二页 = **175页**，即716800B。旧最坏143页，本片增加128KiB；原 MAX_GSTAGE_EXTENTS=1、每extent512页仍保持不变，余337页。source GPA 本身2MiB对齐，因此 local HPA 从父 source 的4096B offset开始也只需要32个L0。

最多175页在同一个既有2MiB G-stage extent中；数组不会跨越非连续 extent。build 仍逐页核32个source L0的连续性。原 `gstage_table_digest:1336` 按 total_pages 哈希整个已用前缀，新增页也进入 receipt digest。这证明静态上限/owner 关系，不代替后续实际双 VM 全部物理资源预检。

## 独立复验与测试边界

Root 冻结 Git 中 264 份输入，共 8,213,692B；逐路径核 blob、mode、长度和SHA256。peer 归档的132份 repository compiler inputs，共4786105B，也全部等于本提交。后续工作区 WIP 未进入本轮编译。

standalone `aperture-host` 的 Cargo.toml、Cargo.lock、src/lib.rs 和 ORIGIN.md 都保留。Root 只将原 repository 绝对前缀替换为冻结目录，Cargo.lock 不变。boot-store、boot-block、reservation、FrameLedger、frames、platform、workspace_memory 和 private aperture 直接编译原模块，G-stage mapper 没有替身。boot_kernel 的 BootKernelTrapFrame、KernelBootstrapExecutionRecord、PreparedKernelHandoff 仅为无方法的 host 类型形状；device completion/read/quiesce 和 hart/HS-Bare 等为 scripted host 事实，host hfence 为空操作。

| Root 命令 | 结果 |
|---|---|
| stable cargo test --locked --offline，host c4-memory-import，--lib -- --test-threads=1 | 141 passed / 0 failed / 0 ignored |
| 同 host，--no-default-features，--lib -- --test-threads=1 | 127 passed / 0 failed / 0 ignored |
| 原 HiveBase cargo build --locked --offline --release --lib，formal-boot,c4-memory-import，riscv64gc-unknown-none-elf | RC0 |
| 原 HiveBase cargo check --locked --offline --lib，默认 features，riscv64gc-unknown-none-elf | RC0 |

共268次执行、142个不同测试。共同测试按不同名称去重：private handoff13、boot_store24、boot_block12、reservation3、FrameLedger20、platform23、workspace_memory43、生成的 control transaction3、原source integration1。三个新增 mapper 测试分别覆盖：

1. 1/511/512/513/16384页的精确映射、下层表边界、R+NX、全体 unused leaf为零，以及source关闭后的完整清除。真实页表是 aligned host 数组；parent/header/相邻地址是synthetic HPA，没有真实M1借用。
2. root/L1/L0互相alias、错对齐、56-bit HPA范围溢出，以及source backing覆盖table的拒绝；拒绝前不发布root或PTE。
3. prepare前unused L0污染、live active/unused L0损坏、preflight拒绝零部分撤销；修复后关闭，再注入orphan L0令closed trap provenance失效。

其余10个private handoff测试和source/control/ledger测试是周边回归。受控工具链stable1.98.1，offline/locked、incremental=0、jobs=2、test stack=64MiB；清除继承SCRIPTOS/flags/wrapper/profile配置，TMPDIR/Cargo target都在Root独占目录。四条命令均RC0，无Root Cargo失败。

为核真实目标编译结果，Root 直接反汇编上述release rlib，无额外Cargo命令。`commit_aperture` 的最后leaf store在0x220、fence在0x224、root store在0x230、hfence在0x234；`commit_close_source` 的lower clear在0x96、fence在0x9e、hfence在0xa2、Closed state store在0xb0。完整输出与工具/输入hash保留。这只是该库的指令顺序，不证明真实hart、TLB、DMA、guest或最终ELF。

## 输入回读及保留历史

Root 保留90份raw `.d`，回读104份repository compiler inputs、251份external hash-only、1份generated host lib；target-generated=0、unresolved=0。host的src/lib.rs按其实际m1_aperture_host depfile owner解析。两个test binaries、实际RV64 rlib、rustc共4项记录hash；rlib额外保留了反汇编输出。264个selected inputs、132个peer joins、104个Root实际compiler joins是不同集合。external bytes没有全部vendoring，不宣称hermetic。

peer初期host package重命名后locked检查RC101、临时lock修正过程和先行测试日志都保留；最终268 executions只由两个final日志及Root复验计数。Root WIP盘点、固定盘点分开保留；查询两个不存在scratch文件名的过程只属metadata lookup，正确文件为owned-cleanup-plan.json和root-cargo-input-readback.json，没有产品或Cargo失败。Luna 对固定包核对18项，全通过；初轮owner文本predicate多余要求`page < SOURCE_L0_TABLE_COUNT`导致checker误报，直接复核实际`for page in 0..SOURCE_L0_TABLE_COUNT`后修正，first_pass_note保留。该过程没有产品变更。

## 下一步的验收门

从原authenticated immutable parent的canonical SYSTEM/normal bounds派生本地只读能力时，必须核local offset、visible length、4096B round-up window和parent实际backing，确认尾部仅零padding、不会映射header或peer。能力绑定attempt/slot generation/source epoch/outer digest/VM kind/workspace/local digest；相同parent epoch和长度不能代替完整本地身份。

成功terminal须在原owner里联合该VM aperture revoke/fence、Bound→Frozen和exact local ack；rollback须联合原cleanup proof、typed rollback ack和Failed。尚Unused的normal由原attempt abort处理，不能伪造kernel回执。父source只能等两侧合法terminal、全部reader和DMA关闭后scrub/free；SYSTEM PM不等待父释放。原generic device grant仍须在retained immutable parent下接合法handoff事实，不能为打开旧source-closed gate提前释放parent。

完整双kernel producer、签名M1 raw、resources/grants、seed Ready/失败consumer、acceptance及QEMU之后，才有证据判断用户要求的登录、shell与普通 `/app`、`/deps`运行。当前整个OS审计目标仍为active。

## 归档与磁盘清理

[固定证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-source-page-aperture-fixed-20261006.tar.gz)：4,188,288B，SHA256 `fe6d1cde8901b875cc2fca8621281dfb2ab6d203eeb8a7867c7dbe2aaa9627f3`；668个普通成员，667个indexed payload，共20,536,446B。逐成员长度/hash回读通过；pre-cleanup和加入cleanup receipt后的final archive分别保留identity。

独立QA及durable archive通过后，仅删除Root独占 `/tmp/scriptos-root-b1-source-page-aperture-review-20261006-d46cee7cc979`（canonical `/private/tmp/...`）。删除前逐inode复核1044份文件，logical 218,685,754B、allocated 221,597,696B，其中Cargo logical 210,434,303B。保留scratch的源码/日志/收据，不清理foreign target、不读取私钥。final report/QA/publication是固定tar之外的后续控制元数据。
