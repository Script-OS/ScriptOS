# F1/BP1：固定原 Assembly 的 ordinary target 合同

## 本项范围

原 F1 task 2.1/BP1 2.1a 的有限字节与 checked resolver 切片。普通目标固定完整
Native Assembly record 的原 RawObjectId，加原112-byte ActionReference，共144字节。
Boot source 仍用112字节，避免在Assembly发布前引用其结果。record已经固定
Store/workspace、完整source ID/长度和Package winner行；source固定完整checked
部署、Entry/variant/provider/Namespace选择，不另存一组派生摘要或host ordinal。

DAG硬切SOSDAG03/v3，node240、原64/2016界和最大39,584字节；configuration硬切
SOSBCF02/v2，header192，显式要求record/source两ID出现在原有序依赖列表。
Selection保持SOSBSL01/v1/128字节、原next-start与last-usable语义。

原NativeLoadPlan接收独立expected Store/Workspace、exactrecord/source与target，
复用完整SOSWSEL2重建和原Action/plan checker。纯检查不认证committed eligibility、
current publications/trust、闭包持有或grant/admission；actual owner须验证原批准
commit/selection历史，retained记录、Prepare/Aborted candidate不构成启动批准。
SYSTEM/User继续使用原共同sealed Start事务和各自独立授权。

## Host 原运行

9个Rust文件变化，原source清单仍646项；本代canonical SHA256为
`75cc2939aaed568705ca00154e00feef8c62c0dd007d7213bea667ab00646ff6`，
与此前Native64的source清单摘要不同，不能以相同项数视作同源。

`target/evidence/native65-target-host-v4`原session95448终止RC0，123.415359916秒。
原Cargo --offline --locked编译及92个实际test binary运行：完整shared/package-native-core/
packaging为1070 passed/0 failed/26 ignored；shared无默认feature为422/0/0。
原compiler JSON与360个独立命名retained compiler文件保全。原receipt：
621919字节/SHA256 `dde593d9c813c36d32ba7e55d9063583ae33dee018c2fb497a74111e78091fab`。

Root新reader-v2一次完整读取1488项/819310828字节并核实际compiler/test身份，receipt：
553107字节/`6b9dcc9983a489ab8bc7c416ffaa006a8c853933a6a9f60b06e6cca46e379a0b`。
真实signed SYSTEM/User corpus核独立Store/workspace/完整owner、错record/source/realm/key、
同source换winner与旧target拒绝、相同Action/root/Entry但不同provider，以及独立重建和
输入重排。fixture publication行只是结构事实，未提供actual committed Head或grant。
shared核完整golden、旧格式拒绝、两个依赖分别缺失、User loader拒绝、整数/容量/短输出
及target/config失败不触及输出。DAG非法图可能已写caller scratch；未扩大其原合同。

## 原失败分代保留

Host-v1原编译RC0，临时目录的nested offline Cargo未读取所需registry config，
`m1_local_kernel_source`为4/1/2；receipt368175字节/
`47fa24b05a3e133878cd9fabb25df5962c8d29398e1f2caa3203cc8674f097cd`。
其571872954字节/1084项owned cache已经清理，279 retained不变。
Host-v2使用全局HOME缓存但缺arrayref v0.3.9，编译RC101；receipt2039字节/
`db8bf741246ba98dc895bd39d25f607d2f932ebe9fde3cc15f287728b7b19977`。
Host-v3独立HOME只链接registry，缺fatfs git checkout，编译RC101；receipt2048字节/
`d8488559077cba6f0f8cf702fb7844aaef91473c49634f2b3a4937d588682ed8`。
新v4独立HOME链接原完整registry/git及既有USTC config，并固定同一Cargo工具。
产品源码未因这三个环境失败改变；旧runner/request/receipt不改、不重跑。
Root reader-v1比较regex tuple与JSON list失配RC1，原代码与failure.json保留；v2只修
比较表示，不重新执行Host/compiler/tests。

## Native 静态证明重审

仅重审并更新native_action、native_assembly、native_load_plan三个原完整module/call/type
closure pins：新wrapper直接复用原Action parse/encode、RawStore ObjectId和原LoadPlan，
没有新增sort、recursion或wrapper分配；host fixture的publication排序不进入Native。
原256/224/2048/656/u64类型与quicksort/pivot界、全部machine资源预算保持。
Root原guard执行10/0通过；说明audit.json为1473字节/
`6f0a86dadd30fcfbb69e34bd6fcda4ce1ab7603b65af9e393887ee688e997b8c`。

## Native65 原构建与静态门

`target/evidence/native65-producer-v1`原session32103终止RC0，211.730794042秒，
646项源码保持同一canonical摘要。20个原call绑定17个实际compiler产物，其中一个
Host Mach-O和16个RV64 ELF；完整39项post-ELF输入、13个批准Native root的15次
原proof执行通过。producer receipt为901字节/
`4f17d5d032d3503808e4120a6a334f493ffe10dcfeda39319bd56eef4c054129`；
completed.json为107022字节/
`f357f1e10c61c9817c5c627842c09027bde593aefda6d51c92c28ece9a95c735`。
Root producer-reader-v1一次完整读取1106项，receipt378735字节/
`d187c54604d7f626ce3049b699277cd6fe6e39f18ef73b18ae35cd75b6500026`。

`target/evidence/native65-static-gates-v1`原session61979终止RC0；两侧实际kernel
分别通过原51项kernel、bootstrap及零frame restore-prefix门，各自frame16反例均RC1
拒绝；HS原stack门及13个对抗测试通过，原资源预算未变。receipt12389字节/
`527dc212b8461261973c711534e3814f8eb862a27c36d41b2df9f2d14d30b294`。
Root static-reader-v1完整读取717项，receipt230755字节/
`dee51982a2e245bc5552d7061374d5dfb750b073e7a959d0b43a991b85eadd70`。

独立reviewer验收`root-native65-target-contract-review-v209/receipt.json`：4884字节/
`835d451f6af54ab33518e4fff5ec9ac79ca58a2b7f492e874de9b9513aea2157`。
Host完整双读1488项/819310828字节；Native完整核1142项/332459252字节，含原
compiler最终12个路径和17个逐call retained产物。SYSTEM/normal共享Cargo输出路径
按各call立即保留产物核对，final cache按最后producer核对，Fresh复用绑定原先同SHA
编译。只批准有限2.1t/BP1 2.1c，未批准完整F1/F2/BP1/BP2或M1。

## 归档与磁盘清理

外部`/Users/lordcasser/workspace/scriptos-evidence/c5-native-target-20261011-v1`
保存847项/12041016字节metadata。原metadata.tar.gz为1545094字节/
`0fec41b424efb946a1ecd95d1cc4b4602b1b762b236a08be69e08e100da2f827`；
manifest.json为295114字节/
`9bd5f054448d3cb912b6c6a12da7eed4b13641e2c3c47f923162f9bb3e12cb7c`。
Root新archive-reader-v1核全部成员与原文件bytes/SHA/mode、gzip CRC/EOF和tar零尾，
receipt332926字节/`cbc7fff2c70446d5e09c9f73d0c2b172baa6c04297837c1eec5eeed0704a3e44`。
归档仅含原request、log、compiler JSON、dependency metadata、receipt和facts；原失败
分代保留，不镜像源码、runner/helper、raw/source、ELF/library或disassembly正文。

reviewer完整核cache并确认原producer停止后，清理本代owned cache。cleanup-v1/v2
在删除前因全局Cargo检查失败；随后只读盘点发现另一项目jarde正在运行Cargo，故新v3
将进程检查收窄到本仓库。v3完整核保留Host产物后已删Host-v4 cache，随后因macOS
`/tmp`解析为`/private/tmp`而失败；未事先持久化cache大小，故不声明其准确回收字节数。
新v4按唯一批准物理路径完成Native65 cache清理：2748项/1647595534字节；失败Host-v2/v3
cache不存在。v4 receipt632462字节/
`23bff10c9010be54c404b69930440bd9be35d31db3cb47fda8b346e75d3d17d5`。
旧cleaner不改、不重跑，共享registry/git及其他项目缓存保持。

v4的logical `/tmp`过滤只核639项Host retained；新retention-reader-v1显式绑定
physical `/private/tmp`，核完整Native目录集合相等及全部366项，与639项Host retained
共1005项/873479888字节，均匹配原facts；两个本代cache目录已消失。该reader receipt
387606字节/`604ea153aad075aa40346490925eb86974a1e7da0c3b0cae2a4f8ba34a64076b`。
磁盘可用空间回到约61GiB。

同一外部目录的immutable `amendment-v1`另存7项/1693049字节清理失败、成功、完整
retention与archive readback metadata；tar191347字节/
`eed99393e3138dcd46cab84be3c0c811d8f89d18f5f7b2dd17b49fc61836fdf5`；
manifest3315字节/`1116e911e5e67577bfcf63d4a574c5c697dff24e56b55c9b5cf20fdc2e8392dd`。
Root新amendment reader核全部成员和原metadata、gzip/tar边界，receipt4918字节/
`89df34e0cd6bd407e8ae33bcc4c10ad265d4c0cad2450abfc1d3331442e7e9c6`。

提交前9个owned Rust文件的`rustfmt --check`、两项`openspec validate --strict
--no-interactive`及owned `git diff --check`均RC0。Luna只读核指定13份文档的112个
Markdown相对链接目标均存在，有限任务与完整开放项的范围一致。

提交`dad85e3aec72ab3ea9500450b583b1c48426fc55`及origin/main已由独立reviewer核同一
23-file范围。其v210另完整双读main847项、amendment7项、1005 retained和两cache
目录消失，归档/清理验收PASS；receipt4695字节/
`5f0a34a795987dcc9bb5e554b4366e17d6dd86e746d8d5bd4e3e2252744c59ba`，原件位于
`target/evidence/root-native65-authority-archive-review-v210/receipt.json`，同一外部
目录另保留字节相同的`independent-final-review-v210.json`。该后验不增加运行验收范围。

## 验收范围

本项只验identity/codec/checked resolver与原Native静态预算；没有执行Guest或普通
launch。committed eligibility/current trust/publications、SYSTEM machine-scoped grant、
User admission、完整closure/NamespaceHandle、普通MM Prepared及actual formal-m1
current/dispatcher/Prepare失败/Abort/Exit/Fault的typed reclaim继续沿原F1/F2/BP1/BP2开放项。
