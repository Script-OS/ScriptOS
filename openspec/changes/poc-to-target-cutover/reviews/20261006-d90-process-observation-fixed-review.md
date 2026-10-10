# Process observation 最终关闭的固定提交复验（2026-10-06）

固定实施 `60dcd3c52b59f6dfea8cbaaff6289cf97d9b0810`（父 `9cb73b95`），逐项核原[四个 task](../../process-observation-final-close-integrity/tasks.md)、[设计](../../process-observation-final-close-integrity/design.md)、[Startup/D90](../../../../docs/architecture/execution/startup-and-exit.md)与原 D130/HandleTable 合同。结论：本地 Process observation 关闭修复及四项限定验收与固定源一致；Root 独立六个 host test 通过。完整正式门仍RC1，普通启动/guest和C5/C7继续开放。

## 原 task 与实际闭环

| 原验收接点 | 固定实现与复核 |
|---|---|
| 1.1：真实 owner与三个 producer | StartPrepare在creator表生成零权利Process观察；ordinary target ProcessSelf沿既有staging/Commit；BootRoot self沿原draft/整组generation。观察只持本地槽，不拥有target。BootRoot producer self-only条件不变，未借其扩大普通来源。 |
| 1.1：最小产品改动 | `lifecycle.rs:19753–19755` 仅将Process分支改为本地观察关闭，不再要求target等于holder。Root将该三行替回原一行后，tests模块之前的全部源码与父提交逐字节相等；其它产品代码未改。ABI12、所有unknown/typed obligations、精确plan/snapshot/generation及原commit尾段保留。 |
| 1.2：StartFailed / Live / mixed | 两个实际target状态各覆盖foreign-only和self+foreign，共四个子例；实际StartPrepare，Close child permit或真实Commit，随后holder fault/Wait freeze、D130、六页host scrub、PublishedD90 prepare/validate/commit。关闭观察后target状态及外部引用不变。 |
| 1.2：Completed / Reused | 不ACK的Completed target保留旧槽；Reused先ACK再实际StartPrepare，同槽new generation、新target为Prepared。随后另一个真实resident-backed holder Prepare/Commit到Live，持原exact creator table，经完整D130/PublishedD90实际关闭旧观察，actual count=1；旧/holder completion、新target与其source snapshot保持。 |
| 1.2：closure / replay /空表 | 共同helper实际核pre/post snapshot、quiescent、closed count、completion record replay；既有self-only/空表与StartPermit completion/ACK两侧回归仍运行。host fixture整表赋值不复制或伪造Process identity。 |
| 1.3：unsupported / snapshot | 实际foreign observer旁注入File，整个PublishedD90 prepare拒绝且表/额度/Reclaiming/无completion不变；仅移除注入项后完整链成功。prepared snapshot失配在修改前拒绝，恢复真实snapshot后validate/commit通过。 |
| 1.3：capability / generation | self grant在plan后Restrict，保留Snapshot right而收窄deadline/budget；用当前snapshot验证旧capability plan拒绝。holder实际完成后独立本地同槽generation+1控制拒绝旧plan，未用该局部控制制造D90 receipt。 |
| 1.3：原closure、binary/栈/容量 | StartPermit terminal/child abort、MemoryControl和BootRoot composite沿原host全量保留。实施默认1048、C4 1146 passed；最终原formal实际越过profile、cross、15份ELF、调用图、栈与格式，未放宽预算。Root另外运行原三个terminal/容量控制及live self。 |
| 1.4：固定源、历史尝试与范围 | 645项正式build inputs前后相等，Root逐项与fixed Git length/SHA核对。保留中间RC130、profile比较RC1、误用rustfmt/恢复和最终RC1；两个非本片模块恢复后未入产品diff。原四task可在本机制范围签收，LIFE-1普通consumer、C5/C7未关闭。 |

## Root 独立执行

固定Git导出Cargo/lock、crates、machines、targets **645** 项，保留Git mode；前后核bytes/SHA/mode，无源码overlay。使用stable工具链、locked/offline、独占Cargo target执行：

| filter / exact control | 实际结果 |
|---|---|
| `published_d90_closes_real_` | RC0，2 passed /1046 filtered；覆盖四个failed/live/mixed子例及两个completed/reused子例 |
| live self final-close | RC0，1 passed /1047 filtered |
| terminal completion/ACK两侧close | RC0，1 passed /1047 filtered |
| aborted terminal与target release交换顺序 | RC0，1 passed /1047 filtered |
| finalized observation容量直到exact close | RC0，1 passed /1047 filtered |

这六个test使用NoopPublication、FakeObjects、fixture scope/layout和host-issued六页scrub receipt。Completed/reused的整张creator表移入actual holder是该host publication的所有权安排；不代签生产Move、实际PM/VU或HiveBase scrub。Root没有新跑完整formal/cross/QEMU，也没有用host通过推断普通guest可达。

Root对实施保存的actual ordinary/formal kernel ELF实际运行readelf，核ELF64/RISC-V（ordinary为EXEC、formal为DYN）及仅ordinary的absolute ABI `0xc`；两份身份分别为1433408B/SHA `271c6dd6e8d9ec6828b207331a77d7bf9b9ba83c1cce937b0c3507eea90d3519`、2443896B/SHA `e76355a7632485858082648440e39e4ce991231b812f2cd52d540598e148f721`。这只证明保存的编译/链接工件与回读，不是Root重新cross-build或运行证据。Root检查器先错误要求两份均EXEC，随后又错误要求formal具备ordinary专属absolute ABI label；两次检查器失败/源码/原输出保留，按实际entry/type合同与有限回读范围修正。各readelf命令本身均RC0；formal ABI/note不由ordinary label代签，未将检查器错误记为产品失败。

## 完整正式门与后续工作

实施最终原formal有14组结果、3690次passed执行/10 ignored，整体 **RC1**：PID808/800、fixed_megapage237/236、raw624/610三项均实际REGRESSION。三项在F1原完整日志已存在，D90没有增加命中；先前只列PID/raw的摘要已[另行勘误](20261006-debt-regression-delta-review.md)。3690不是唯一用例数，未到signed raw/kernel root semantics或guest。

源码闭环修复不代签approved immutable Assembly/exact target、machine scoped grant/User admission、Namespace、普通MM Prepared或实际普通assembler/PM consumer；登录、shell、`/app`、`/deps`继续按原C5/M1任务验收。fixed-megapage反例分类单独立项，旧PID/raw实际consumer仍由原C6/C7替代/退役。

实施[完整证据](../../process-observation-final-close-integrity/evidence/20261006-process-observation.md)及[原归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/process-observation-final-close-integrity/evidence/20261006-process-observation.tar.xz)保全904 manifest payload/905文件、15actualELF及全部尝试。Root六例、645输入、生产diff核对、固定来源、ELF/readelf、独立库存与专属清理见[本轮证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/d90-process-observation-fixed-20261006.tar.gz)和[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/d90-process-observation-fixed-20261006-manifest.json)。Root仅改审计/立项文档，未修改产品、规则、基线、profile或签名key。
