# F1 Boot SYSTEM issuer 内部容量预留与取消

状态：独立 v218 接受有限内部 task 2.1v；Host、同源实际 RV64 静态门、保全与 owned cache 清理通过。完整 2.1/F1/F2/M1 保持开放。

## 实施边界

复用原 LA 表和 move-only `PreparedBootLaunchCapacity`，在原 BootRoot LA 之外预留一枚
`BootIssuerReserved`。它只有 exact owner、boot generation、role 和 child budget；没有
scope、grant、调用者 handle 或签发权。原 token、P/T/permit、Building AS、初始表和
publication reservation 全部先检查，再原子绑定两枚 LA。当前局部 child spare 检查
不证明整代普通 child 容量准入；后续 machine joint gate 必须独立批准整代需求。

同一 optional issuer Ref 沿原 capacity、draft、materialization receipt、ledger plan、
materialization/capacity/rollback digest 传递。不能按槽位扫描重建或遗漏 Some。
ledger 拒绝 root↔issuer、issuer↔issuer 的同物理槽冲突，包括不同 generation。
未交付 producer 的预留阻止原 StartCommit；root LA 的 revoke/epoch mutation 也不能
遗弃它。原 whole-root 只读预检之后，capacity abort 或 StartFailed typed cancel 才退还
exact issuer。D90 只回收原 root，不碰取消后被其它 root 复用的 issuer 槽。

当前 machine source、初始表及 ABI14 不变，现有 trusted issuer mint 仍要求 Live owner。
本片不产生 Prepared issuer、不发布 capability、不启用 operation 2；full generation
ordinary child admission、trusted machine approval、typed producer/source delivery、
ABI15/实际 formal dispatcher 仍须后续同源联合切换。assembler 生产名字关联、普通
MM/Start/VU/pager/Exit/Fault 与完整 F1/F2/M1 继续开放。本轮未执行 Guest。

## Host 原机制验证与失败历史

固定 `nightly-2026-07-20`，offline/locked、jobs=2、incremental=0，原
`RUST_MIN_STACK=33554432`；编译并无过滤执行 kernel formal-m1/default lib tests。
formal **1276 passed / 0 failed / 4 ignored**，default **1111 / 0 / 4**，共 **2387 / 0 / 8**。
五个新测试均在两套实际 binary 执行：

| 用例 | 覆盖与限制 |
| --- | --- |
| 原 token preflight/abort | child=0/2/u32MAX、原 publication reservation seam 拒绝、错 owner generation、重复附加均零修改；abort 拒绝返回原 token，成功只退两枚 exact LA。publication 拒绝是原 FakePublication 组件控制，不代签机器 admission。 |
| generationMAX | 容量没有 authority scope；MAX generation 取消后进入原 Retired，不能复用。 |
| draft identity/StartCommit | 原 unproduced StartCommit 拒绝，Live-only mint 拒绝 Prepared owner；issuer owner/boot generation/role、None/Some 与重建身份漂移拒绝，root revoke/epoch 不遗弃预留。 |
| 原 unpublished D90 | 空表及真实 staged ProcessSelf 两种路径，经原 detach/fault rollback/typed table abort/StartFailed/scrub/D90；A cancel 后，B 的真实 BootRoot capacity 复用 A issuer 槽新 generation。A 迟到 abort/failure、D90 和 ledger AlreadyCompleted 保持 B 两枚 LA、P/T/permit、AS、原表及 epoch 不变。随后 B 原 capacity abort/reclaim。 |
| ledger receipt | 独立 synthetic ledger 控制沿原 receipt admission/preflight 保留 Some，digest 对 None/Some/改 generation 不同；两种 root 顺序和跨 root LA 物理槽 aliases 均拒绝且 phase/transition/roots 不变。它不证明 production approval。 |

Host v1 原 RC101：formal 1275/1/4，default 未运行；新 ledger fixture 的 resident pages
与原 blueprint 不符，11101:47 返回 InvalidRootReceipt。v2 原 RC101：formal 1275/1/4，
default 未运行；RootB 已 BootReserved，其 public Process handles lookup 应拒绝，311:22
实际 StaleHandle。修复只改 fixture 和对原 publication table 的 token 定位观察；没有
放宽 public lookup。v3 终端 RC0 / 57.176578541 秒。执行过的 runner、日志和回执均未编辑或重跑。

| 原回执 | bytes | SHA-256 |
| --- | ---: | --- |
| Host v1 | 174314 | 72ad3aeeea9663497b1fb66a79f6d5652636d8fa294959af91c53f39fb025672 |
| Host v2 | 174315 | 7bdd5837be6fc18bf82a4f92b7d93810a5f3d1a9b38acff8a1e4981c6be0edaf |
| Host v3 | 256740 | 0363cc3b2a501a8be71cf2468bdeb474e9889bf5c9824c62e037f4c475310036 |
| Root Host reader v1 | 544266 | f4b00a28f07add53f6160062c132cfac8fd08b26d01c1c424d852c0466e2754c |

原路径为 `target/evidence/f1-boot-issuer-capacity-host-v{1,2,3}/` 和
`target/evidence/f1-boot-issuer-capacity-host-reader-v1/`。Root 完整核验 **1418 facts /
1339269992 bytes**，含当前 source、tools、原 compiler JSONL/未过滤 stdout/stderr、实际
binary、全部 compiler files/cache/retained；v1/v2 源图仅作为各自历史事实。

## 同源实际 RV64 门

Host v3、Native68 和当前静态门使用同一 **650 文件** source inventory，canonical
SHA-256 `f4d60809a40d5ab09a54204661a2c67ef351663ab499c6d18e8f8de9309d757f`。
原 signed producer RC0 / **190.125350042 秒**，source_stable=true；20 次原调用全部 RC0，
17 个实际 compiler binary bindings、39 个 post-ELF 输入及原 Native13 Stack/SP proof 通过。
原产物 `/tmp/scriptos-native68-artifacts-20261011`，macOS 物理路径 `/private/tmp/...`。
producer 终端 receipt 901 bytes / `5b25bc7f1601af05d9dd2bc454bdf2041ba00c1576f5126d48930dfa3bb745e5`；
full reader 核 **1110 facts**，380129 bytes / `bfa225a4681768a52744bb1759a1f7780a5a88934567c27235e70aeb173c7930`。

两侧实际 kernel 各 **53** 原门、各 frame16 restore-prefix RC1 负控及 HS **13 tests** 通过；
kernel stack=65536、IPC token limit=507904、11 LA 槽和 machine/Native 预算未提高。
原 static receipt 12401 bytes / `5d35dca58b8794ed6ea55417732a66e994627772fa446eb152091823359d7e69`；
static full reader 核 **721 facts**，232117 bytes / `0647ed5e37101320bd82784fa8a5c2f443ddf5aaa69daab0d880ec0434d78147`。
以上仅证明当前实际编译产物和静态预算，不证明 issuer 生产交付或普通应用运行。

## 保全与磁盘

Root retention reader 在清理前完整读回三轮 Host 的 **443 retained files** 和 Native68
完整实体目录 **366 files**，合计 **809 files / 810460758 bytes**；receipt 310694 bytes /
`02ca3446d4e3f82a0fa6a7a1ec64ce15019001d0a60beaa7235691adc15190ee`。
独立原始 cache/compiler/retained 读回完成后，仅清理本轮三份 Host cache 与 Native68 Cargo cache：
**4340 files / 3082423544 bytes**。原809文件和整个外置metadata目录 before/after 全字节不变。
cleanup receipt **976182 bytes / `568d86bf533005f6428d8f6cc61253d03dd768c8d20160880e04ce41819bb350`**；
post-cleanup reader 再核四个 cache 路径不存在和全部809原件，receipt **310741 bytes /
`2dda1ef03a5ba8f16b1fb1c9cb501b70ebad5a9697baebb1932448b3d16fcb61`**。共享registry/git与其它项目未处理。

外置目录 `/Users/lordcasser/workspace/scriptos-evidence/f1-boot-issuer-capacity-20261011-v1/initial-metadata`：
metadata.tar.gz **578179 bytes / `51e08bcabfede0e9b877782eab053456b0abb5e2859d53494715235e0c10627d`**，
manifest.json **29909 bytes / `7a917f394c1f691bec04b06bc4f5b51eb82be298ad915ee936cd2f2dd623c232`**。
**93 members / 3308693 member bytes** 全员 hash、CRC/EOF/tar zero tail 读回通过。
只外拷 stopped request/receipt/stack/fact-map JSON metadata；源码、tool、compiler JSONL
诊断、日志、ELF、raw、library 正文均留在完整 fact-bound 原路径。

## 独立验收

v218 已独立 paired full read Host **1419 facts / 1339281076 bytes**，确认当前同源650
和两阶段五个新测试无过滤通过。Host readback 原件 767297 bytes /
`95df1c0d5396d987b640b309666442939bf487be9c684fc8736c53d8ad3152c5`。
随后独立 Native/static/retention/archive 原件 paired full read **1660 unique facts /
1080341047 bytes**；原20calls/17bindings/39postELF/Native13、两侧53与HS13、809retained、
93metadata members/CRC/EOF/4608 zero tail 均通过。当前12个 cache executables 按原最后
writer核验；system kernel被normal原调用覆盖的执行路径由原system retained精确保留。

v218 verdict 为 `ACCEPT_FINITE_INTERNAL_C5_TASK_2_1V_ONLY`，无新增确认缺陷。
三份审查metadata经Root paired FD/O_NOFOLLOW全路径打开、原before/after与retained
逐字读回复制至外置 `independent-review-v218/`：

| 原件 | bytes | SHA-256 |
| --- | ---: | --- |
| receipt.json | 18260 | 9d81bdfa294ca991cc5f8dd106494ebf8ae33f58e1bb0068e6e1cddade47cd60 |
| host-readback.json | 767297 | 95df1c0d5396d987b640b309666442939bf487be9c684fc8736c53d8ad3152c5 |
| native-and-static-readback.json | 920348 | c8c278b09c3925d1680bcff0d748ba9d21ac75162387b21080b7c4a672d94624 |

Root首次metadata复制误读 `result` 字段而非实际 `verdict`，在首份copy前KeyError停止，
仅产生空目标目录；没有清理cache或改变原件。新调用绑定actual verdict/source650后
三份完整复制通过；failure metadata单独保留，不重跑旧调用。retention.json为
**3167 bytes / `d72a8ab681ddba321fcbe92b3c27a3acc4b70347f163640ce7be410a8959b3c0`**。
清理与Root首次copy失败的metadata另保存在外置 `post-cleanup-metadata/`：
7 members / 1915855 member bytes，tar **176820 bytes /
`5c81293b05415a8bece3037ebdd015f02877689b999fe545b2bd3444dde772b4`**，manifest **3671 bytes /
`ea9042c70ea8c2a664916dfa2cf68a513baa5a476b0a4c5b2162de27d2b00c5d`**；
成员完整hash/CRC/EOF/zero tail核验通过，初始归档和三份v218metadata保持原样。

独立验收只关闭2.1v；后续machine source/typed producer/ABI15与actual formal接点仍须联合实施。
顶层 2.1.2、2.1、3.1 与完整 F1/F2/M1 保持开放，不归档本 change。
