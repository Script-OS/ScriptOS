# lore-store 内容、树根与旧磁盘逐项审计（2026-10-03）

本轮核对 retained `lore-store` 的 E1/E2a/E2b、FS-1/FS-4/CLOCK-2 声明、STORE-1 生产撤回边界和 C5 VFS 接缝，共26项。确认四项 P2，分别立项，均 **PROPOSED、未实施**：

1. [FS 根身份](../../legacy-lore-fs-root-provenance/proposal.md)：普通文件内容提交可被误识别为恢复根；合法写入失败后重建 FS，旧文件不可见、payload 目录出现。
2. [rollback 发布顺序](../../legacy-lore-rollback-publication/proposal.md)：切换分支后读取失败留下 target current/tip + old tree，下一写入会串入旧分支内容。
3. [树 namespace 校验](../../legacy-lore-tree-namespace-validation/proposal.md)：恢复接受非法点分量和缺少父目录的文件条目。
4. [旧磁盘准入](../../legacy-lore-disk-mount-admission/proposal.md)：重挂载接受错误版本/未claim/超界used/日志尾部，坏日志还会提前消耗claim。

这些是当前保留库的真实 host 结果。DiskBackend 已撤出生产路径，Repo/FsBackend 及旧 StoreIpc 不是正式 RawStore/VFS，不能据此宣称正式系统盘、ResolutionRoot 或普通用户 `/app`/`/deps` 有同样缺陷或已可运行。没有修改 OS 实现、ABI、预算、lock、权威正文或原 task 勾选；C5 apply 状态不变。

## 输入与证据层级

基线 HEAD：`e7c67970b24755fbf7c9c9a45a8db3a25d250f76`。Atlas 已 project(open)→scoped search；缓存覆盖仅2个文件，部分符号位置过期，以物理源码 SHA/行号为准。Luna 只做声明/consumer 盘点及一次既有测试执行，结论由本审计核对。

- [盘点](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/lore-store-20261003/inventory.json)：11项 crate Rust/Cargo 文件，3个 integration targets，16个精确属性/fn位置；src 内部测试0项。
- [执行记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/lore-store-20261003/test-execution.json)：stable 1.98.1，绝对 cargo/RUSTC/RUSTDOC，显式 `aarch64-apple-darwin` host target，offline、incremental=0、独占 Cargo target。一次执行 RC0，disk=2、E1=6、FS=8；unit/doc各0项，不计为额外测试。27项执行输入前后 SHA 一致。
- [最终观察](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/lore-store-20261003/observations.json)：14个独立 case，真实 unchanged workspace rlib。SectorIo 是4-sector host fixture；rollback 错误经 FsStore 注入，Repo/FsBackend 真实执行。无需注入错误的合法文件/容量路径也触发根误识别。没有 guest、legacy IPC、真实设备、掉电、Flush、页表或授权复验。
- 初次观察启动被输入断言中止（RC1、0 link/0观察）：并行工作仅更新 plan 的 zinit 参考取舍。保全初始27输入、真实工具返回和 diff，刷新这一个文档后继续；同时修正 runner 对测试 RC 字段的引用，该错误未曾进入执行。首轮13观察 RC0；新增根身份 case 后最终14观察 RC0，重复13项不累加。归档首轮因两个文档行段末尾越界而中止（RC1、未清缓存），修正行段后完成，记录保全。原始日志及两版 observer 源码见[执行归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/lore-store-20261003/raw-execution.zip)。
- [最终快照](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/lore-store-20261003/raw-inputs.zip)共30输入：27项执行范围，其中 plan 的并行更新已单独记录；另3项正式 VFS/D133/D137上下文在观察之后只读冻结。没有把30项都称为测试时输入。源码/Cargo/consumer字节一致；[编号源码](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/lore-store-20261003/source-slices.json)、manifest 与只读 verifier 保全对账。

本轮没有重复 Power/shutdown 已完成的24项审计；其源码未变。也不重复计入原 Persistent RawStore 101项或 VFS 27项测试。

## 逐项核对

表内 `fs`/`store`/`backend`/`object`/`chunker` 是 `crates/lore-store/src/*.rs`；全部行段绑定冻结 SHA，见 source-slices。既有测试名称与执行归属见 inventory/test-execution，未将测试覆盖外推到其没有验证的错误路径。

| 项 | task/spec 与验收点 | 当前实现及证据 | 判断 |
|---|---|---|---|
| L01 | STORE-1 ACTIVE、旧任务为机制证据 | plan STORE-1 保留撤回记录；旧 E1/E2a/E2b 只是 crate 语义，当前 RawStore 有另一个正式 owner/格式 | 不把16项 lore tests 当成 STORE-1 完成；过期 Evidence limit 已归原同步提案 |
| L02 | 2026-08-23 production withdrawal；RawStore §9 | DiskBackend/SectorIo/half claim/512B超块不解析 raw v1，不接 production Endpoint，不入 raw image，不作 fallback | 保持退役边界；未重新构建/检查镜像 |
| L03 | E1 no_std + alloc 与依赖 | lib/Cargo 无 crate features，blake3 锁定版本由 Cargo.lock；host 编译实际通过 | 仅证明此库 host 构建；未证明 RISC-V 或服务预算 |
| L04 | E1 内容寻址与域分离 | object 的 chunk/manifest/commit 各有 domain；seq 不进 commit identity | 既有去重/checkout测试通过，未确认新缺陷 |
| L05 | E1 不可变对象与去重统计 | StoreBackend 按地址去重，MemBackend 不覆盖；Repo chunk→manifest→commit 顺序发布 tip | 既有 dedup 测试通过；backend 不自行校验任意 put 地址，完整性由 Repo 检出验证 |
| L06 | E1 revision parent/seq | commit 当前仅0/1父，history 沿第一父链且 seq 下界防御 | 不将公共 Commit 的任意大 Vec 或2^64写次数当成本轮可达缺陷 |
| L07 | E1 history 只读/哈希校验 | store 202–235逐 commit get/hash/parse，真实 revision_chain 测试通过 | history 是全链返回接口；其工作量不等同 FS walk_limit，见 L24 |
| L08 | E1 branch isolation | create复制当前tip、空tip拒绝、switch仅改current；branches_commit_independently通过 | 分支指针仅 RAM，Repo::new 不恢复它们；不是 durable 分支声明 |
| L09 | E1 checkout materialize/verify | store 266–302校验 commit/manifest/每个chunk，精确长度parser与错误分类 | checkout_materializes_and_verifies通过；没有 streaming/output quota或formal receipt证明 |
| L10 | E1 chunk deterministic/bounded | chunker实现、CHUNK_MIN/AVG/MAX、cross-boundary及bounded测试 | 两项既有测试通过；不裁定与外部 FastCDC 论文逐算法等价，也不把平均大小当硬上限 |
| L11 | E2b StoreBackend单owner边界 | trait只有get/put/has/stats；legacy service-store持Repo，service-vfs经FsStore IPC使用 | 单库抽象不证明正式Endpoint单权威；当前消费者盘点已保全 |
| L12 | 旧 Disk 分区、去重、重挂载 | 两个既有disk tests通过；disk-valid实际attach读回3byte、sector写0 | 正向能力成立，不能覆盖 L13–L16的损坏准入 |
| L13 | attach“已claim半区”/版本 | backend 273–329只验magic；version2与claim0均attach Ok并读回 | P2，归旧磁盘准入项；没有正式raw v1准入反例 |
| L14 | used必须在半区几何范围 | mount/attach以min截断used；512byte半区接受used513，并读回476byte payload | P2，同项；拒绝超界应保全损坏事实，不能用clamp冒充合法 |
| L15 | 日志精确结束、无半对象 | rebuild_index循环后未校验pos==used；39byte记录声明used40仍Ok | P2，同项；已有对象长度越界拒绝不能覆盖不足完整头的尾部 |
| L16 | mount确定性拒绝不消耗claim | claim先写、后扫描；坏log首次Err后claim0=1，重试选part1 | P2，同项；仅要求已知准入拒绝不提前写claim，不推导所有I/O Err零效果 |
| L17 | disk持久发布/失败恢复证据 | SectorIo无Flush；put先对象/索引/used，最后super stats，可失败且接口未承诺Err原子性 | 未额外立“所有Err零写/掉电安全”项目；现有库无该合同，正式两Flush/session/recovery已在RawStore审计 |
| L18 | FS-1树编码/CoW与当前D133 | fs模块如实为全树序列化+块去重；fs_tree_serialization及dedup通过 | 不是per-dir路径复制B+树；正式CoW格式待C5实现，不能把旧机制当当前格式 |
| L19 | FS编辑失败不推进已发布根 | write先提交file，再提交树；cap失败当时FS tip/tree保持 | P2根身份接缝：Repo blob tip推进允许留对象，但重建不能把其当FS root；单独“清理所有孤儿对象”并非最小修复 |
| L20 | bootstrap只恢复FS树提交 | find_newest_tree靠parse_tree成功判用途；合法树形文件+NoSpace后重建将file commit当root | P2，root provenance项；更强magic/parse/known_revs仍不能证明用途 |
| L21 | FS规范化路径与父目录闭包 | parse_tree仅UTF-8/顺序/长度，接受`/a/../hidden`与孤儿`/ghost/child`；root ls空，孤儿direct read Ok | P2，namespace校验项；没有formal symlink/ResolutionRoot越权证据；不顺带新增file object/size全图验证 |
| L22 | rollback已知tip错误链 | fs 579–590先switch/current再checkout/parse；注入checkout Err后main current/tip配s1 tree | P2，发布顺序项；后续write与重建证明s1-only进入main，并非只看返回Err |
| L23 | rollback未知分支错误链 | fs 592–600先switch再history；history Err后target current、ZERO tip、旧tree | P2，同项；不采用可再次失败的反向switch作为恢复方案 |
| L24 | FS WALK_LIMIT=64的实际边界 | FsStore for Repo先完整history，find再take64；131commit时实际get=323=131+64×3，空树符合旧策略 | root provenance项记录并拆解该架构债务；64只限content probes，通用history无界返回不改；正式owner预算不由此代签 |
| L25 | 旧IPC重建/数据面与C5 E2 | StoreIpc known_revs同时含树/文件；集外为空、checkout最多16KiB、branch tag截4byte | 已有VFS/C5迁移范围，未运行guest/IPC；不能把known_revs称作root identity或跨重启恢复；不额外开兼容服务 |
| L26 | FS snapshot/mtime/ino与D137；普通app/deps | 8个FS tests含正向snapshot/rollback、v0mtime、virtual_ino；snapshot只是branch create+switch | 不证明静止workspace cut、VM/进程恢复、登录/ordinary launch或`/app`/`/deps`；正式D137/C5 H/E/F仍独立 |

## 判断边界

树类型没有明确身份时，malformed LFST 与普通 blob 无法仅凭字节区分。tree-malformed-magic 观察确实回落旧树，但不将“magic相同必须一律报错”另立修复：普通文件本来允许此字节。先闭合 root provenance，再决定已选树的格式错误；tree-blob-control 保全普通blob跳过的正向行为。

Disk 的统计重建、并发claim、超大整数/分配边界和put错误后的RAM/介质差异均需以实际合同及可达性评估；本轮没有据此扩大为新的 durable store 架构。历史 seq 溢出、公开对象编码任意超大 Vec 等未构造可达路径，不列为确认缺陷。格式/根选择/rollback分别拆项，不将整个 retained 库的退役工作混成一次大重写。

四项可以在旧路径继续保留时最小修复，也可以由既有 C5/C7 精确替代/删除闭环关闭；不能为了演示路径增加第二套持久根、namespace、事务或恢复 manager。正式接口与架构正文的修改另按原 OpenSpec 项目推进。

## 验证与交付

16项既有测试只执行一次；14项最终现状观察全RC0，其中断言证明当前错误行为而不是修复通过。初始中止、13项首轮和14项最终日志均保全。四项提案20个task全未勾选；四个change加umbrella strict共五条命令，其原输出见 evidence/validation。

专属 `lore-cargo` 与 observer binary 已按 cleanup记录删除，原始日志/源代码/输入zip保留。README/plan仅加入本轮导航：Git index候选采用基线HEAD+精确插入，34项并行tracked设计改动保留在工作树；测试时与观察时的plan差异单独归档，不混入提交。只读 `verify.py --current` 对照manifest、输入、现状观察、测试声明/实际执行、提案状态、导航/外部改动及cleanup；任何后续源变动需重新判定证据有效性。
