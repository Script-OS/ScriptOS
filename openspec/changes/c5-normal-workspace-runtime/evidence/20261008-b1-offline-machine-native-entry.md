# B1 原机器 provisioning：离线 Native 入口

日期：2026-10-08。parent `aad0999bf9df4015dbfe19cb413a59997d5adab1`。这是原 `2.2-local-compile-producer` 的有限离线制品生成片，完整2.2/M1继续开放。

## 生产闭环

`crates/boot/build-m1-machine.py` 是单一离线机器入口。它固定实际 nightly Cargo/rustc/rustdoc 路径，清除 ambient compiler wrappers、RUSTFLAGS 和 SCRIPTOS 输入，以 offline/locked、jobs2、incremental0 串行构建。参数只选择外部输出/target目录、外部provenance signing input、generation和toolchain；output与target必须新建、在checkout外且互不包含，private key另在三者之外。原 `build-m1-machine` CLI 是无authority的三个data helper阶段，不能单独代签实际Native编译关系。

原机器配置新增明确M1部署值，先于任何ELF：SYSTEM roles1/2/3/4/5/6/7/8/11、NORMAL1/2/3/11、workspace1/2、generation及identity/charge revision1；SYSTEM stacks KiB64/128/64/64/64/512/64/128/256，NORMAL64/128/64/256；kernel stack64KiB、table256KiB。它们是独立选择的policy输入，不是语义最低值或physical admission。两侧placement、resource/digest、control/32MiB slots、SYSTEM Device aperture、Catalog、boot/provenance rosters均复用原机器值；root memory按role投影原1024/1024/1024 ceilings，workspace4096/2048/2048和四项512 reserves原值保留。

同一Raw9 policy固定caller order和exclusive domains1…9。Package/Identity/Credential沿原read subset7，两Assembler沿原preparation subset511（不含ReleaseObject）；尚未接线的Audit/VFS/Environment只选DescribeSession1，其实际业务grants／transport仍属原后续任务。RawStore、Package和双Assembler真实ELF消耗原emitter输出，原owner与metadata／Ready／startup门保留；无新运行时owner或配置registry。

1. `root-profiles` 由编译进producer的机器值生成Raw／两Assembler include，并留同一machine-input记录。
2. Native driver实际构建SYSTEM9／NORMAL4，复制各ELF及每项compiler、target、Cargo argv、codegen、linker契约。NORMAL PM/MM/Audit是合法缓存复用，不能称十三独立fresh编译。
3. `prepare-kernels` 用原九／四owners、Catalog、memory和完整profile生成两份精确local source及十三原build-provenance记录。外部PKCS8必须匹配原compiled epoch1两key roster；machine boot epoch7独立。本次使用既有公开QEMU test builder key，private input不入repo或归档，不声称生产部署信任批准。
4. 两actual `sos-kernel-formal-m1` 编译启用required feature `formal-m1`，它沿原feature启用c4-memory-import；每侧精确env include同时在实际Cargo dep-info中出现，编译前后byte/SHA相等，SYSTEM ELF在NORMAL覆盖共同Cargo bin路径前复制。
5. driver在每个阶段前后核已记录实际artifact／include，并在postELF构造前固化36项actual-build bindings。CLI重新构造相同owners并逐字核原十三provenance、机器输入与actual pre-ELF sources，然后以实际两个kernel plan/image批准重建完整typed `new_m1` Manifest，走原whole source gate及shared parser。只留Debug Manifest与policy/source digest、actual plan/image和source，不新建Manifest codec或Rust emitter。

四个真实身份记录是可回读的SHA-256 records：当前parent revision；625项实际scoped source byte/SHA清单；实际toolchain/环境及cargo/rustc/rustdoc binary SHA；实际driver／compiled producer SHA和版本。不是旧C4的1…/2…/3…/4…常量，也不是E18 A5/epoch7 fixture roster。它们是build-history输入，不能当运行时授权。

## 最终实际 gate

最终 `source-v5`／`actual-v6` 独立完成19calls，625项scoped source在所有阶段保持不变。原当前source、retained snapshots、各Native argv/contracts/include/dep-info/ELF、完整source对象和实际签名由Root回读1518checks／0failed；13次Ed25519复验对应11个distinct记录。没有独立BLAKE3或hermetic process read trace声明。

- SYSTEM ELF：2523312B，SHA `3aa70540f57a67b386105382c2bab20125fb20b438609ed32c50885fed3f8654`（最终receipt为准）。
- NORMAL ELF：2506856B，SHA `a14e16a4a994b9b9510fdeb037db44bd330638131d13564a13787f5b64fb4591`。两侧fresh=false，四PT_LOAD保留原纯ZeroedPrivate BSS25038848B；plan512B、六mapping。完整BSS仍需backing，不产生资源退款。
- `source.bin`：6750400B，SHA `52e4218927193f30d6413767b6afdb91e2db44fcb5349313deec4186bfc518c0`，generation23、workspaces1/2、SYSTEM38／NORMAL18 objects；source+4096 header在原32MiB槽内，余量26799936B。
- 14项入口／漂移控制通过：非法phase／多参数／zero sequence、foreign key、machine input、原provenance、local sources互换、actual Cargo contract漂移、no-clobber、原actual bindings正例、kernel pair互换／include漂移／missing artifact及单因素去binding门post-stage控制。拒绝项不创建assembled输出，原实际输入全等保留。
- 单独CLI helper换pair会重新构建Manifest而RC0；该helper自身不证明Native来源。最终driver基于实际compiler facts在Manifest构造前拒此漂移。因果控制复用retained实际Native输入，只重放post stage，不称第二次完整Native编译或guest实验。
- 当前packaging host lib190passed／0failed／21ignored，实际host receipt保留binary和source before-after；strict OpenSpec与owned diff check通过。

## 保留的失败边界

v1在Cargo代理选择处、任何build之前失败；v2/source-v1 host两处引用类型错误；v3/source-v2 host/profile成功后被PATH上的stable rustc拒绝Native PM；v4/source-v3完整十三部署roots／prepare成功后因错误kernel bin/feature在编译前拒绝；v5/source-v4曾独立完成闭环，随后补driver跨阶段实际binding，不能合并它与最终v6称same-source。各请求、stdout/JSON diagnostics、stderr、receipt、source版本与counterexample均保留。Root首次reader错误地把Package linker后LTO flags当路径，RC1脚本及原因保留，修正shlex解析后的1518/0才计gate。

## 磁盘与交付边界

先为旧v1…v5实际输出、source-v1…v4和全部旧target dep-info／inventory创建本地prior-attempt archive，实际3600payload+manifest逐path/mode/byte/SHA回读通过后清理五个自有旧target。删除5214files逻辑cache的准确分项见 `logs/prior-attempt-archive-cleanup.json`；总2759204363B，本片最终v6 target暂保留待最终归档验证。其他线程draft target未触碰。

候选审查、最终archive/member验证与本项target清理事实在完成后追加。原 `2.2-local-compile-producer`、同final Manifest→actual HiveBase compiled consumer、已独立登记的两selector、完整startup/physical/nested-stack/ordinary headroom、actual protected I/O/publication、B3/B4和双guest继续开放。没有protected slot签名或disk publisher、HB启动、物理freeze、实际MM退款、普通app或guest完成声明。

## 冻结候选审查与最终保留

独立 review 对本有限离线制品生成片给出 PASS／candidate STOP，未确认新的产品阻断项。原5716文件／274780822逻辑字节、760目录和五条候选路径逐mode/byte/SHA保持冻结。审查原九文件3316151B及outside freeze逐字增量保留在archive的`independent-candidate-review-v1/`；main6587B，SHA `dab44ff4594b880a6a53c67b0d85e70420c7a98da2553ba4853ff2a1efb24e01`，outside2302B，SHA `4dd202992dd2009b4354864df40921dcd310adb4f762d79fcaaf036e4eb9c7b7`。

独立Root回读3096/0与补充59/0分别核构建事实、签名、原ELF加载段到canonical page image/BSS关系及Git边界；不合并称全系统测试。实施侧Luna再次独立核19calls／625inputs／36bindings，报告9742B、SHA `927bade02e0c37c764d09f3f2897bf4f4dcc4fbeeda14797a5e5a116894ddc0f`；Root新增四身份记录实际tool binaries等9checks/0，报告790B、SHA `6679a8965674e8ff5bb924dd631a0fb7c8040d401145f14e19217e0805683067`。这些报告、原候选freeze和实际归档脚本只新增保留，原候选前缀未改。

最终同名`.tar.xz`为15026552B，SHA `e1faaa57cb6f84caf6c4b4d19f095bce68c3a7128bb7bb910bfb103155f312b3`：5731payload／279796954逻辑字节加manifest，共5732实际members；3664重复内容以仅指向先前regular member的合法hardlink保留。实际解压流逐path/mode/byte/SHA及link关系核验，manifest1161489B、SHA `797bf4e4efe78d60dbd73224f445af196a70b77835d53705a84aee67f4f9edca`。全部保留payload再次全等后，按原inventory清理本项v6 target2584files／1466710269逻辑字节；target确认不存在，保留payload清理后仍全等。清理receipt在外置`/tmp/scriptos-b1-offline-machine-final-archive-20261008.json`，不自指加入已冻结archive。全片共清理7798files／4225914632逻辑字节自有Cargo cache，未触碰其他线程target。最终提交只包含原机器policy、两离线入口、tasks、本记录与归档六路径；全M1开放边界不变。
