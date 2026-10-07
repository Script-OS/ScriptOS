# B1 同最终 M1 Manifest 的实际编译消费接线

2026-10-08；parent `b47cfa74a5fad616b3b503db6852912b2279364b`。只关闭原 `2.2-local-compile-producer` 下的 `2.2-compiled-m1-manifest-consumer`，不另建 provisioning owner。

## 同一值的源码投影与入口

原post-ELF producer已经用实际SYSTEM9/NORMAL4 artifacts、同pre-ELF两个include及两份actual kernel ELF构造唯一typed M1 Manifest，并通过原approved source encoder/readback。新增 `emit_m1_machine_manifest_source` 只消费该值：先 `validate`，strict reject C3，然后逐字段投影14个构造参数。两root原emitter分别放SYSTEM/NORMAL内模块；RawStore原emitter消费同final topology的既有post-ELF root projection，保持九caller rows及semantic roles。所有common值、两placement、public boot/provenance roster、Catalog、local memory和actual kernel revision/plan/image approvals均来自该Manifest；Debug只作回读比较，不作构造输入或第二配置。

shared现有resource/optional interrupt仅增加10个只读const getters，包括完整cells及canonical zero tail。原constructor、is_well_formed、canonical digest全等；原root/raw/local emitter和既有测试正文全等。复用现有C3ProfileSourceError，不增加codec/owner。模块说明改为typed policy projection，准确包含public roster与post-ELF approval facts，未序列化私钥或detached provenance文档。

CLI在原complete source gate成功后，从同manifest写 `machine-manifest.rs`。新 `boot-formal-m1` 通过compile include取该完整模块，调用原 `claim_init_hart` / `start_formal_with_dtb`；formal-m1 feature接原formal-boot并带c4-memory-import。原driver在assemble-source后绑定全部输出，沿原HS none-elf/linker/codegen配方编译actual M1入口，核exact include/env/dep-info/前后字节及actual artifact。无环顺序是pre-ELF→两SoS kernel ELF→最终Manifest/source→HS ELF；最终Manifest不反向进入kernel include。

原625编译输入只改5个existing产品文件，另加1个M1 bin，共626；其余620原输入全等。六产品路径之外仅task/本证据/最终archive归本片。Luna先核14参数/类型/static借用，再核actual delta；未运行Cargo，未发现具体缺陷。

## 实际执行与回读

固定实际 `nightly-2026-07-20` Cargo/rustc/rustdoc，offline/locked、jobs2、incremental0和外部独占targets。所有main workspace source before/after均626项全等；保留actual工具hash/argv/env/dep-info/产物及源码快照。formatter仅用于新增草稿，使用已安装stable rustfmt；固定Native工具缺rustfmt，没有安装或更改工具链。

| 实际gate | 结果 |
|---|---|
| 新两项host source tests | 2 passed / 0 failed，RC0 |
| 原packaging lib回归 | 192 passed / 0 failed / 21 ignored，RC0；ignored未执行 |
| 完整唯一offline driver | 20calls全部RC0，137.124489875s |
| 同generated module的实际host inspector | fresh编译并执行RC0，完整Manifest/digests全等，source parse成功 |
| 原committed625 baseline请求正式M1 target | RC101，missing formal-m1 feature，编译前拒绝 |

三个typed source fixtures实际编译运行，完整Debug和policy digest相等；覆盖optional interrupt None/Some、2及32cells、extended、resource全部字段、512/4096 geometry、normal placement、epoch/attempts、public rosters及Catalog差异。原C3与结构可构造但canonical resource digest错误的Manifest拒绝。fixture只是源码投影控制，非唯一machine provisioning/physical admission。两次roundtrip及最终inspector私有锁都从root原记录开始按private scope归一，30个非自身version/source/checksum tuples全等；5个dependency arrays按scope不同，不声称完整record相等。

完整driver实际生产13部署roots及两份fresh SoS kernel；NORMAL PM/MM/Audit合法复用同ELF cache，未称13全部fresh。原epoch1两key provenance roster与machine epoch7分别使用；Root独立Ed25519复验13份签名、11distinct records，外部PKCS8从未复制或输出字节。stock32MiB source6750400B、SHA `e868ac61c549839d8e40146258da3a2ffa2ef67f9250e1973d088257db266820`，扣4096B slot prefix后余26799936B。原pure NOLOAD BSS25038848B及原quota保持；本片不是物理freeze或decommit退款。

actual `boot-formal-m1` ELF960024B，SHA `982040b58e4e858a7156b6925dedae76e2c02393538863b4a7e8f276a5f851b3`，fresh=false；actual generated include173640B，SHA `fa8d5cb979a213022689f7b4617dfd1b3de860b761a2073f11fc02d656eb388e`，env与actual dep-info及before/after绑定。实际HiveBase formal-boot+c4依赖fresh=false，rlib4415680B SHA `b15a09b635a57fe96096628441607c0fbcd1dbaa9ccb69c77fc8f7eee50fc98b`及rmeta/dep-info保留。

actual host inspector编译同一个canonical include，binary1201200B、SHA `2e3fcd6a96c63cec7c603a5fabeaaf88c0fddf50ea713deafc060212752ba9a1`；577128B完整Manifest观察值SHA `e8c9d955b37d770050b7675fc03ab9ce49eb679ad20cde49a9f202ac318388fe`与同CLI输出逐字相等。policy/source digest分别32B全等，并用compiled Manifest经原M1BootSourcePolicy/View校验同6750400B canonical source。不是仅比较源码hash或单digest；也不是硬件caller执行。

Root最终现有Native配方回读1539checks/0，包括626 retained/current、20calls、actual13root契约/13签名、两kernel/源对象、actual HS RV64 ET_EXEC/entry/LOAD/c4/features/include/产物，以及compiled完整Manifest/source关系。独立冻结审阅的计数将在交付后另记，不与该producer本地计数合并。

## 拒绝控制和未完成尝试

旧baseline只有C3 target/feature；同actual HS request在原625副本中因缺formal-m1 feature于编译前RC101。这证明旧编译接线缺失，不当作guest运行故障。原 `check_build_inputs` actual Python body另在实际include/HS artifact的隔离副本执行：同值接受，仅追加source comment或仅翻转ELF副本一字节各准确拒绝；peer文件与原actual产物稳定。它们是原data-binding gate控制，不是compiler tampering、完整driver反事实或硬件测试。

第一次host inspector用metadata --no-deps并未normalize私有dependency closure，随后locked build在任何编译前RC101；原锁/请求/日志保留。v2用full offline metadata归一30tuple后，locked actual build/execute成功，没有产品修改或Native重跑。首次未编译test草稿误把sort后的boot_bindings首row当Audit；Root在Cargo前改为semantic `boot_binding(SystemAudit)`，草稿保留且未计失败测试。固定Native工具未安装rustfmt的查询也不算产品失败。

## 开放边界与保留

本片只验收同final M1 Manifest的编译消费入口。实际signed M1 outer slot/raw image仍未接原生产CLI；C3 writer正确只接受旧格式，provenance/source digest/HS编译不代签outer slot认证。此镜像片沿原2.2后续独立推进。

完整resource/full nested call-stack/physical/I/O、private retained handoff/protected publication、两VM首次发布/NORMAL进入、MM退款/Assembler Ready后链、Audit A2–A4持久化、B3 RPC、登录/shell/普通app与/app、/deps/guest，以及2.2-local-compile-producer/2.2/2.3/2.5/M1全部保持开放。没有新owner、fallback、预算增加或放宽门。

全部候选源码、实际20calls/contracts/产物/失败日志、完整compiled readback、Root/Luna/计划记录保留；自有checks718files/274341614B与native2470files/1438716320B已精确inventory，共3188files/1713057934逻辑字节，等待独立candidate STOP及真实archive/member验证后清理。其他线程targets未触碰。

## 独立审阅与最终交付

原冻结候选1988files/120339267逻辑字节、260目录模式及8owned由独立Luna单次实读匹配。Root最终4745checks/0failed，直接关键冻结输入228、当前worktree输入637；其中含Luna观察ledger/F核对，不是4745次执行测试或Root第二次全扫。签收PASS/有限STOP，主报告6549B SHA `ec1bdd8d6851ad40bde550e9fd35033de52d6e36598a81242fdb358696d2461d`，归档于 `independent-compiled-manifest-candidate-review-v1/`；outside原8文件3532056B同时保留。该独立计数不与producer1539合并。

Root审阅v1未执行syntax草稿、v2两检查器假失败及v3修正保留：分别核F NULhex/baseline plain Git表示，和实际formal/c4/原空default feature。产品及validator没有改变。交付retention helper首试因旧outside schema假设KeyError，在复制或清理之前停止；原脚本和记录保留，修正为实际绝对路径list后全部精确匹配。没有重跑产品/Cargo。

最终 `20261008-b1-m1-compiled-manifest-consumer.tar.xz` 为13193880B，SHA `0e5fbfc734a60de92949c6e832b7b9a1dc53d6320f81344a2db3f08871dc9e04`。payload2003files/125232540逻辑字节，另有412285B manifest，实际2004members；manifest SHA `4ca46e729befdff7fb3f337bfcd5e78853d57e26542bb7a6f60668e812f19965`。原候选、独立报告、原freeze和归档/retention helpers均保留。实际流式读取每项bytes/mode/SHA、完整member集合及734个只指向先前regular member的hardlink，验收后payload保持稳定。

真实member验收完成且两个自有target均与完整inventory逐字匹配后，仅清理 `/tmp/scriptos-b1-m1-compiled-manifest-checks-target-20261008`（718files/274341614B）和 `/tmp/scriptos-b1-m1-compiled-manifest-native-target-v1-20261008`（2470files/1438716320B），合计3188files/1713057934逻辑字节，均确认absent；其他线程targets未触碰。原1988payload与8owned清理前后匹配freeze。本MD只在其后追加交付事实，commit/push和fixed checkpoint另行绑定，不再次归档review提交。OpenSpec strict校验通过；完整M1边界保持上述开放。
