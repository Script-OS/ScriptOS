# Native load recipe 逐项审计与原测试复验（2026-10-04）

本轮承接[Native host 加载路径](20261003-native-load-path.md)的 recipe 静态核对及[依赖闭包审计](20261003-dependency-native-load.md)，按 task4.2、NATIVE-1/ASM-1 和 C5 F2/F5 检查 recipe 的解析、定义地址、显式 provider、字节物化与失败不写输出合同。16项未确认新增实现缺陷；六项原 `packaging --test native_load` 测试全部通过。没有新建提案、修改产品/原 task/架构或执行 guest。

## Task/spec 逐项核对

| 编号 | 原条款 | 实现、原测试及证据边界 |
|---|---|---|
| NR01 | task4.2 与 NATIVE-1/ASM-1/F2/F5 的不同出口 | recipe 是无权威 host 模板接口，没有 AssemblyRevision、完整 self/profile/provenance/current trust、传递闭包或 MM 安装。当前 C5 三个设计勾选不代表 runtime；六项 recipe tests 不闭合 ordinary launch、登录、shell 或运行期 /app、/deps。旧4.2完成记录不修改。 |
| NR02 | 共用 ELF carrier 和唯一 file-backed dynamic 来源 | `native_elf::rv64_header:350` 核 RV64 ET_DYN/RVC/header/PH≤256；`native_dynamic::parse:123` 和 `Image::at:68` 固定唯一完整 LOAD 文件范围、checked端点、PT_DYNAMIC file/VA同源和filesz=memsz。源头相同，recipe不从section headers补救；该 dynamic 范围在本轮静态读，不重复计旧dynamic8tests。 |
| NR03 | LOAD 权限、容量、对齐与页间几何 | `native_load::parse:126` 固定非零memsz、filesz≤memsz、完整文件范围、R/RX/RW、至少4KiB power-of-two alignment与VA/file congruence，checked end再向页外取整；首页0、有序且页范围不重叠。原 geometry test 的越界/对齐/权限变异拒绝通过。有限变异不代全ELF语料。 |
| NR04 | GNU_STACK 几何与 kernel 栈预算分层 | recipe 恰好一个GNU_STACK RW/zero size，TLS等未支持PH拒绝。正文仍带旧kernel256/240KiB副本，此已归[kernel-stack-fact-reconciliation](../../kernel-stack-fact-reconciliation/proposal.md)两个未实施文档任务；本轮不重复立项、不扩栈、不把 GNU_STACK 当 Native VU实际栈容量。 |
| NR05 | RELRO 前缀与最终权限请求 | parse 固定唯一非空R RELRO，VA起点等于RW LOAD起点、memory范围在段内、结束页对齐、file offset同源且filesz不超段；`final_page_flags:111` 只报告R或原段权限。原 geometry及full/sectionless测试通过；没有调用MM安装、写权撤销或seal。 |
| NR06 | PIE entry 与实际定义几何 | PIE entry进入 `function_range:358`，偶地址且至少2 bytes file-backed RX；其它entry0。`native_elf::check_package_contents:48` 另核manifest ROLE_ENTRY一致。原 entry变异和provider entry=None通过，但不证明启动 ABI/Entry 实际执行。 |
| NR07 | Eager-only tag 支持集 | `check_tags:533` 要求 NOW 三种声明之一；限定FLAGS/FLAGS_1和零DEBUG/BIND_NOW，拒绝REL/TEXTREL/constructor/RPATH/未知行为，不建lazy resolver。GnuHash可随必需SysV声明共存，recipe不证明hash遍历语义。原 unsupported tag三例通过，其余支持集静态核对。 |
| NR08 | RELA/PLT 表及有界次数 | parse/rela_table配对地址/size、24-byte entry、非空、合计≤4096，唯一LOAD文件承载；RELA与PLT虚拟范围不重叠，PLTREL/RELAENT/RELACOUNT前缀精确。原表长/类型/计数变异拒绝通过；没有新增恶意 ELF generator。 |
| NR09 | 写入目标完整RW、对齐、唯一 | `writable:341` checked address+size，全部8-byte目标位于RW段且8-byte aligned；排序后重复offset拒绝。PLT只准GOT保留16-byte前缀后的完整RELRO槽，slot总数加唯一offset闭合 eager写入。原目标和重复offset变异拒绝；不把host写入当MM PTE权限证据。 |
| NR10 | 自身定义与 RELATIVE one-past | `definition:371` 检查FUNC addend0且完整file-backed RX，OBJECT非空完整段、addend在0..size；`own_pointer:353` 允许自身实际段及恰好段尾形成指针。原 BSS测试把RELATIVE写在0x34d8、值为base+0x34e8，后续BSS仍零；形成指针并未解引用段外，也不允许段外写8 bytes。 |
| NR11 | exact NEEDED ordinal 及实际 provider definition | `relocation_bindings:433` 先核 provider数量及每个ordinal的符号合同，然后按原dynsym index→import.needed_ordinal找exact name/version/type/OBJECT size，再查真实definition。无SONAME全局搜索、递归provider装载或格式fallback。两个显式provider与sectionless provider在原test中物化；完整transitive closure仍归source-bound plan。 |
| NR12 | recipe 的 placement 与 plan 的 whole-closure 门 | `materialize:480` checked base+image、各LOAD alignment及包含gap的页范围；同一base且raw逐字相同的显式复用按recipe合同允许。`native_load_plan::materialize:256` 则先预检完整checked成员，distinct byte-identical members仍禁止重叠。两层不矛盾：recipe无member身份。原recipe overlap/overflow test通过，完整plan tests引用旧N14证据、不计本轮六项。 |
| NR13 | Err 路径在输出副作用前完成 | materialize先检查容量、所有placement/provider、全部relative bindings和最终base+value，把完整writes准备好后才fill/copy/store；前驱未checked的端点不进入后续无失败尾段。原sentinel test验证bad alignment、overlap、overflow、missing/wrong provider、容量不足及symbol-only兼容但真实definition不在RX的错误；返回Err时destination保持0xa5。 |
| NR14 | 完整/去section bytes、BSS、gap与尾部 | 原 `real_relocations_bss_and_final_permissions_survive_section_removal` 用两份consumer、三份provider及两个consumer bases共12次物化，检查三类重定位值、RX复制、BSS/gap零、0x4010 buffer尾部16 bytes保留。full/sectionless对象raw身份不同，不声称整份输出逐字相同；函数检查的是明确字段/范围，未执行生成代码。 |
| NR15 | 必需文件承载的截断拒绝 | 原 `every_required_file_backed_prefix_is_rejected` 对consumer的required LOAD file end1240和provider1的872逐字节前缀检查，共2112次断言，属于一项测试。覆盖len<required end，不等于全部raw截断、notes/attributes/profile验证或完整 hostile corpus。fixture facts只读固定字段，不另造生产validator。 |
| NR16 | 真实consumer、旧证据和本轮计数 | package self/profile和checked LoadPlan消费recipe；该host核心的存在不证明service Entry已装载普通app。旧Native报告明确recipe静态核对、仅跑dynamic8；旧dependency102由五个记录target组成，未列native_load，这不是历史从未运行的声明。本轮六次exact执行各1项、总6项原测试；mutations/2112断言/12物化不累计成额外tests。 |

## 冻结、命令与交付

baseline `ca929033ba2227697dc01afaa6907bcc78d86260`；10个Cargo path crates，318份完整输入=300份源码/构建/fixture/machine输入+18份合同/原报告/原task和待修正项目，**300份均与HEAD相同**。外部 literal includes递归捕获，三个既有machine宏来源显式捕获；实际构建的52份rustc depfiles列出137个本地依赖路径，全部在freeze内。保守收集包含未消费的test/bin资产，不据此宣称所有targets都已运行，也不是compiler/registry/environment/generated全闭包证明。Luna十份指定文件与Root archive独立对齐。

显式rustup stable RUSTC/RUSTDOC 1.98.1、aarch64-apple-darwin、locked/offline；关闭incremental/debug并清除继承Rust flags，不依赖Host默认tool混用。版本2条、Cargo no-run构建1条、六条original exact测试、两条OpenSpec strict，共11条commands全部RC0；所有318输入每条前后无漂移。Cargo还为integration test编译了五个host producer辅助bin，它们没有执行或生成image；本轮归档实际测试binary及完整compiler JSON，不把编译辅助程序算作root/guest运行。

[证据目录](https://github.com/Script-OS/ScriptOS/tree/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-recipe-20261004)保存完整输入、commands/原始stdout/stderr、six-test census、五份真实fixture的字段/原bytes身份、physical witness、Luna inventory与hash对齐、实际depfiles、测试binary、cleanup/publication/manifest及只读verifier。测试binary归档验证后只清本轮专属Cargo缓存，不清其它agent目录。`--current` 严格区分冻结输入漂移与plan精确导航插入。

本轮无产品/原task/架构修改、无新增修复提案、无QEMU/RV64/签名/普通launch运行。既有kernel stack文字修正保留原两个未实施任务；F2/F5仍需要MM实际映射与封页、SDK/actual deps调用、Start/InitialHandles、退出回收及真实用户/namespace/stdIO消费者。整体OS审计继续。
