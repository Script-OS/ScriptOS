# F1 2.1h：原机器选择的 Assembly writer 与同盘恢复

## 交付

在唯一 SYSTEM assembler 的 RawStore domain 4 接通机器选择的 Native/headless Assembly。原 Package/current-trust/完整 graph/Namespace/source Action 检查成功后，只转移私有 source/record；final Clock、临时 graph drop 与 MM outer clear 成功后才进入 writer。source、record、每条 journal 各有 internal claim 和永久 business Ref，保留先于公开 Head。AssemblyHead 的 exact CAS 是唯一选择线性点，随后追加同 token/base/candidate 的 Committed。

恢复读取完整原 journal 链及全部本地 record/source 闭包。unchanged-base Prepare 继续原操作，不同候选拒绝；reply loss 不另造 token。NoChange 必须同时匹配 actual Head、完整历史与独立当前 machine candidate。unknown raw 效果本代停止，完成返回还须通过原 Clock/MM/cleanup 门。

history 上限直接取原 mem/runtime 几何：64 个 32 KiB arena pages，分别取整 scratch、最大 source/record、journal 与 Ref sequence 数组。最大 scratch 时容纳 6582 条 journal；首次新操作先 reserve old+2，pending reserve old+1，NoChange reserve old history。未扩 arena、请求预算或 deadline。

## 实际验收

- 同一 **Source646**，canonical map SHA256 `5d63b25aec807abf84616474f4f6f8aef49c74f311b11fc668dd8c6cd67e86d0`：完整 system-services **391/0/0**；最小 `m1-boot,package-verification` 下七项 **7/0/0**。覆盖每个 durable reply loss 后的原操作恢复、nonempty base/new selection、保留与 Head 顺序、unchanged-base pending、不同候选拒绝、丢失历史 claim/Ref 或坏 source 的零修复拒绝、publication 前预算拒绝、同原 allocator 的两次几何分配。
- Native64 原 **20 calls / 17 ELF bindings** 完成，181.307 秒、输入稳定；Native13、两侧 kernel51/bootstrap/restore-prefix、16 项 restore 拒绝与 HS13 原门通过。原排序 namespace/type/algorithm/closure 保护 10/0，资源上限未放宽。
- C3 增补观察器首次启动 **RC0 / 808.332 秒**，同一停止盘重启 **RC0 / 1147.762 秒**。各有原 **21 events / 9 canonical Ready Success / post-nine restore-finish**。重启 mandatory cold receipt SHA、父 exact12 文件、额外 sidecars、producer/source/ELF/firmware/tools 均保持稳定。原 OBSERVER literal、helper/main/reducer AST 和 1800 秒预算保持；增加的公开 metadata hooks 使这两轮与未修改的原 strict driver 有别。
- 官方 Shared SDK 完整解码首次 **410**、重启 **493** 组 Received/ReplyCommit，均全部配对、kernel Success 零尾。active BootGeneration **1** 来自 Role6/11 与 Ready 同 frame 的独立 BootCtx；重启 Clock epoch 2 不等同 BootGeneration 2。
- 首次 **44** 个获准 domain-4 请求中，实际 CAS 顺序为 source retention **71**、record retention **80**、Prepare retention **84**、Prepare journal Head **85**、AssemblyHead **88**、Committed retention **92**、Committed journal Head **93**。Assembly/Prepare/Committed 实际长度 **256/224/224**；记录 ID 来自完整官方 typed Begin/CAS 输入，未用离线重算 PackageRevision。
- 已停止盘的限定 reader 先核 selected anchor/transaction、完整逻辑 Object/Ref roots、六条当前 business Ref、四个 internal claims 和四个 headers，再仅读三个已知非 SOURCE body。首次 **44 pages / anchor97**，重启 **46 pages / anchor188**；三对象完整认证、官方 canonical parse、`check_successor` 和 `reconcile_head` 均通过。完整 genesis Prepare/1→Committed/2 链、AssemblyHead88/JournalHead93 和四条保留 Ref 在重启后一致。
- 重启 **25** 个 domain-4 请求全部为 DescribeSession **4**、ReadRef **12**、ReadObjectRange **9**，**mutations=0**。结合三原记录与当前 Heads、原完整历史/source 检查及实际 Role11 Ready，确认此机器选择下的有限实际 **NoChange 恢复**。整盘 hash 因其他 domain 写入而变化，未声称全盘字节不变。

SOURCE 没有被离线读取或输出。其认证另以实际原编译 features、实际 `.d`/generated profile、SYSTEM assembler ELF **648224 bytes / a84dcf5e9785af4d5b892b555802ec7caea1345e08135215cef30db8b9912584**、独立 machine Some(selection) 和两轮实际 Role11 Ready 绑定。原 fail-stop 控制流要求完整 `read_boot_source/check_source`、current Package graph/trust/action、candidate 双重校验、恢复历史 source 复核及 heap cleanup 均成功后才到唯一 Ready。这是已绑定实物的控制流推断，不能由 SourceHeader 单独得出。

namespace 范围追至原 assemble-source→`write_m1_raw_image`→Manifest suffix getter 与 block-driver：四个 protected ranges 的 max end 为 133120 LBA，block512，96 MiB 盘的 normal suffix offset **68157440**、bytes **32505856**、63488 blocks。reader 聚合页上限 1024；不执行全盘 mount 或未知对象读取。

## 原失败与清理

Native63 在 Audit whole-lib sort fingerprint 拒绝，原 RC1/无 completed/无 Guest 保留。重审模块/cfg 与原有排序数量、元素和算法界后，Native64 新 producer 才通过。原 guard-v1 9/1 与后续 v2 10/0 分代保留。

旧 Native62 最小 host 配置的 E0432 保留；当前 host 用原 mem 常量、ScriptOS target 用 runtime heap 重导出的同一几何，两配置重新通过。原 SDK build 的 compiler JSON 成功但 retention wrapper 因 basename 冲突返回 RC1，部分输出保留；独立 post-execution reader 从原 compiler artifacts 完整保留 executable/依赖，再验证后续实际执行，未改写原失败。早期 terminal-reader 的路径、ReceiveError 处理失败，以及执行后 v1 工具误改和按原 SHA 精确恢复的更正均保留，新版本分别执行。

仅清理本轮拥有的 cargo target：Native63/64 各约 1.65 GB、host 两个 cache、SDK/record-reader cache。每次先完成 Root/独立 reviewer 的原编译、实际执行和 retained 对读，再核保留工件前后字节/SHA一致；没有清理其他 agent 的文件。

## 证据与范围

Root receipts：cold terminal `cbf884ecc8a722c6814d268da558b11446d325f8b34c13cf08d94d12b4621925`；cold SDK `299e255f5e575fdd7bc196b653bcf9f7a678d8f35c243df3ae42d5dc56845bb5`；cold records `8e4b8d26c21f0f2843d018e6356bde7fd01ad45ef169da1c251f312b8c714067`；restart SDK `2dc6e319469d1e6619f14e77c6890b6572d6790f1018021e2ef5d138e84c9bc9`；restart records `7af62eb43ecbacd8cdf51627fb241718887dfc32ae6f4346612e602fac6275ed`；SOURCE cold/restart checker `885efd63eaee49ccfe13c39a26dd1b4d8495fba43d9362ed7a7f9f9db97ab538` / `e16eb740faa80f5bc01e5e36a34841c121fca6f8290a98c7446109e7b1086438`。独立 review 的完整编译、records、源码与两轮 NoChange 组合验收通过。

不可变 metadata 归档位于 `/Users/lordcasser/workspace/scriptos-evidence/c5-native-assembly-20261011-v1`：`metadata.tar.gz` **3079686 bytes / 17ab34454edeaf41bee6edce94d25d0b40b3f7959a41c2d3c7280d66839621dd**，`manifest.json` **192169 bytes / 83c96ba67369e60d0cb6a1838594145bf0b2aa25ebeea8ea8f3704e92fb024c9**。Root 完整复读 567 members / 23166084 metadata bytes，核原路径字节、SHA、mode、gzip CRC/EOF 与 tar 零尾；reader receipt **216544 bytes / aa0ae48ed4c2622cf9fec142c5ea2a247192e2d4a33e02a7c7d059f212317fdd**。

原 manifest 显式记录不存在的 `native64-c5-public-terminal-reader-v1`；实际历史目录名为 `native64-c5-public-terminal-reader-candidate-v1`。未改原归档，另在 `/Users/lordcasser/workspace/scriptos-evidence/c5-native-assembly-20261011-amendment-v1` 补其原失败与执行后精确恢复更正：`metadata.tar.gz` **31510 bytes / 4cb5cf64bf9892b62e87b750fa941b58b1679d684a7a9bf4c9125cc3ed8bec2a**，`manifest.json` **2979 bytes / 731fb269be408aca2a0d2bffb99d4654de9d5c0c33b0eb335243ca716a5d4e15**，四个 metadata members / 219166 bytes。原 reader 工具完整事实仍为 **33650 bytes / 12ab9376843e0f711a5144f0a5fac8dde4b38e1fe862db5bd358fa15c1751f3c**，未重新执行。

只归档原日志、request/receipt、compiler JSON、公开 sidecars 和 fact maps；source/tool/raw/ELF 身体保留在原处并由完整事实引用。独立归档 gate 完整复读通过，receipt **3342 bytes / 5b7d0f426dda10d28c85c990941ba9f42dd817727adf0f0c3d3ba0a911478900**；有限 writer gate receipt **9662 bytes / 0f6c248a27935653cd13a317186a0d6c0b08e9b482bbd2b729bf8c060e644ad8**。

只关闭 2.1h 的 machine-selected writer/恢复接点。不交付 ordinary exact target、批准/grant、LaunchAuthority、NamespaceHandle、MM Prepared、普通 Start 或 NORMAL；完整 2.1/F1/M1、A3 压力及 Write/Flush 动态恢复另验。
