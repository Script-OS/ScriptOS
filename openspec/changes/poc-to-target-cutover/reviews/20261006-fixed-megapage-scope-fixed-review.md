# 固定用户大页分类修复的固定提交复核（2026-10-06）

接受固定实施 `59cf4e86503a1d80f18855dc68491f151825da2e`（父 `1bf9f391`）的原[四项任务](../../architecture-debt-fixed-megapage-scope/tasks.md)。Root 独立运行两侧完整语料的八条命令和十一项宿主控制，均符合预期。此处验收分类器及其错误传播；当前完整债务门仍 RC1，C5/C7 和普通启动、登录、shell、`/app`、`/deps` 运行任务继续开放。

## 原 task/spec 逐项核对

| 接点 | 固定实现和独立结论 |
|---|---|
| 1.1：职责与两个反例 | 对照 P0-C、C7 §15.6 和[原差异审计](20261006-debt-regression-delta-review.md)：DTB HALF 是 enabled RAM union/reservation 长度，Native `.place` 是 checked host plan 的两项 bases；它们均不要求固定用户2MiB映射。真实 retained 消费者继续计入原类别。 |
| 1.2：限定修改 | 仅原分类 case 加入 fixed_megapage 及三行完整 path/source 等值过滤。Root精确还原这四个修改行后，整个 checker 与父提交逐字相等；原 pattern、baseline、计数与拒绝路径全保留。没有改 Rust fixture、扩大目录/tests 排除或新增 parser/债务权威。 |
| 1.3：完整两侧 | 初始固定4315的156 eligible文件、当前固定59的463文件；Root 核全部候选Git bytes/mode及执行前后内容。当前所有候选内容另与实施采用的fixed60逐字相等。同一当前baseline和最终规则用于两侧；父规则details作对照。 |
| 1.3：实际差异 | 初始fixed 236→236，当前237→235；完整details的path/source multiset只去除两条已确认反例，其余11类别和全部保留行相等。PID808/800、raw624/610仍REGRESSION。当前235已是本轮执行值，不能将其称为归零。 |
| 1.3：外部控制 | 十一项Root语料覆盖两条精确合法行、空语料、same-file/same-line真实消费者、错path和近似空白，以及scan/classification/count/非法数字/坏记录失败。保留MEGAPAGE、map_block和unmap_block；错误控制均RC2，未当无匹配处理。 |
| 1.4：交付与历史 | 原四task勾选仅覆盖本片；P0-C新增一条进展，F1/D90原237/236及三项失败日志保持。sh语法、两项目strict、引用与限定diff通过；产品、profile、raw key、C5/C7和原运行授权未改。 |

## Root 实际执行

从固定Git导出原scanner的全部候选扩展文件，再按原rg glob确认完整eligible集合。初始只在临时目录应用同一当前baseline和待核规则；不以旧baseline的PID819或不同旧classifier比较。固定源输入身份、各步骤命令、stdout/stderr、工具版本和最终源码mode/bytes核对均保全。

| 完整 corpus | 父规则details RC / fixed | 最终 default / details / expect-zero RC | 最终 fixed |
|---|---|---|---|
| 初始4315 | 0 / 236 | 0 / 0 / 1 | 236/236 |
| 当前59 | 1 / 237 | 1 / 1 / 1 | 235/236 |

以上共八次完整调用，expect-zero两次都实际拒绝。另有十一项临时文本控制，各调用details+expect-zero：合法两条及无匹配RC0，其余真例、错path和近似行RC1，五个扫描/分类/计数错误控制RC2。它们只验证scanner，不是新的Rust test functions或运行机制。

固定[实施归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-fixed-megapage-scope/evidence/20261006-fixed-megapage-scope.tar.xz)有802文件/801 manifest payload、2706696B、SHA `baa754ad0f761d54ade2ef8f6b66b1f73734ef754113b58c8aacbf88b310fea6`。Luna逐项读回成员、619 eligible输入、十四个实施宿主案例及父/最终两规则的完整收据；这些实施结果不与Root十一项相加。保留三个早期suite编排错误和首次坏记录控制只测到raw的边界，最终控制确实定位第四个fixed类别。WIP打包增补后的成员数已在固定MD更正，不记为固定实现缺陷。

Root[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/fixed-megapage-scope-fixed-20261006.tar.gz)为982923B、SHA `e4c055f9cc757ed9f6128cc504414af57e7da0eb8ebd4e83ad445e7628f37f6f`，75文件/74payload、13份固定源；[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/fixed-megapage-scope-fixed-20261006-manifest.json)及包内收据可复核完整命令、输入、逐命中源行、控制和库存。逐成员回读后仅清理自己的 `/tmp/scriptos-root-megapage-59cf4e86503a-sll7ka3p`：682files/23407297logical bytes，Cargo为0，未触及共享target。

本片没有重新运行完整formal、producer、signed raw、kernel root语义或guest；它不证明当前OS已能登录或执行普通应用。后续仍按原[B1 2.2/2.3](../../c5-normal-workspace-runtime/tasks.md)交付真实双VM生产来源与consumer，并沿[F1/BP1](../../c5-native-application-launch/tasks.md)闭合获批准的持久exact目标、machine grant/User admission、Namespace和MM Prepared。宿主分类通过不补出这些来源，也不要求另建重复审计项目。
