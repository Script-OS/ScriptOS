# B1 M1 本地普通消费者有限覆盖对账

## 固定范围与计数更正

实现基线为已 push 并精确回读的 `2574fee61656144142d33122e634a9b874950e0c`。本次只对原 `2.3.2` 的当前 boot-root local consumer 范围做最终证据对账，不改产品代码，不运行 Cargo。五个已完成子项分别交付 Clock/ProcessSelf、MM、C4、Device 和 Entropy；各项因果 red、source/shape/transport 分层控制、host suite 与原 RV64 library 仍按原证据验收，不能把本次源码审核称为新增执行。

父 `bf42ad96` 的 runtime C3 具名条件为60条，覆盖28个函数；最终仅已接受的三个 Entropy 条件删除，余57条。Root 保存并读完最终28个完整函数，其他25个 body 与父提交逐字节相同。Luna v3 将119个同名引用解析为118个实际直接调用：shared6、native55、test57；排除一个 Lifecycle 同名方法，未解析0。旧 v1/v2 和 v3 旧 group-count 字段保留为历史 invalid 报告，不进入最终计数。

60条只代表 C3 具名条件子集。runtime 补表另有4条 C4 alias index 条件、6次 canonical role-array 常量读取、2项 ROOT_COUNT 容量声明和8次 ready-mask 数字检查；没有该补表匹配形式的 numeric match arm 或 matches pattern。四条 C4 alias 仅在同源 getter 合法返回 `Ok(None)` 的旧 single-source 分支；身份错误拒绝，不降格为 None。role-array 下标读取角色值，不据其选择实际 runtime 身份。ROOT_COUNT 的7/11声明分别受 not-c4/c4 feature 控制，是已有数组容量；实际启动资源 freeze 继续归 `2.3-resource-startup`。函数局部 cfg 为 none 不代表忽略外层 impl/type/module 条件。

## 路径审核

同一原 ledger 保留 authenticated local identity，完整 lease/inventory/blueprint 绑定后投影 SYSTEM 或 NORMAL；合法 single 源为 None，missing/foreign/stale source 拒绝。所有本项 ordinary caller/provider 均从该源的实际 role 和受批准合同选择。当前 SYSTEM9/NORMAL4 的 PM/MM/Audit 坐标始终0/1/2，MM/Block/RNG codec坐标分别1/3/4；NORMAL 不含 Block/RNG/Entropy/Raw/Package provider。

| 已审核路径 | 身份、阶段和副作用门 |
| --- | --- |
| Start/Invocation 与 MM操作 | 同源实际 client/provider、MM row slot/op、C4 actual provider 分派先于固定 codec；普通请求不能从旧 index 碰撞取得权限。 |
| Receive、bulk、Reply | current provider StartFact/receipt、实际 caller/route、IPC provenance、grant/rights/profile/custody 与结果复验；Reply 的纯解析发生在 provider 准入后，caller 全链在效果前核验。 |
| Wait、Take/Cancel/Close、Device与Entropy | 原 full Buffer/Invocation/Endpoint/WaitCore、revocation、budget 和 commit revalidation；Entropy Many 使用实际 role7及实际 caller 的 Random route。 |
| PM/MM FirstVU、Ready、permit与切换 | 原 ledger Active/pre-Ready 或已提交阶段、完整 current execution/StartFact/receipt、同代 plan、实际 HandleTable/WaitSource/AddressSpace 和 MM handoff/MemoryControl。不是 ordinary User admission。 |
| Audit materializer | pre-Active 已批准 blueprint 的 Audit2，真实 draft/process/epoch/address-space/private spool 和 AuditStream grant；不需要 runtime Active getter。 |
| MemoryControl 特殊映射 | Raw/Entropy 原精确 owner/provider role、直接依赖、mode/class、同源实际 blueprint/profile、live layout/route/Secret binding 与 custody；完整 DAG 仍归 Manifest 原门。 |
| ledger/builder 与 native routing | 具名 Foundation 坐标、通用 bounds/root identity、same-source role 与已批准 profile/initial grants；formal PM permit路由核 current PM，普通服务由实际 role 合同派发。 |

跨模块七文件机械清点含200个生产函数/声明条目、195份完整函数快照及423条测试命中行。具名表含42条表达式、10个符号；五个match entry/38行均为实际role codec，另608行通用bounds/object identity列示。Root逐项读具名及role codec相关上下文，不声称195函数全部全文语义审核。原始条目与 Root 分类一并归档；其泛化 `roots[root_index]`、count bounds 或对象身份比较不能等同于固定数值的服务选择器。外置测试模块、字符串 `.find` 和声明容量分别列示，不能称实际 native execution。

`preflight_formal_mm_wait_resume` 在冻结 crates 中只有定义与源码断言 `.find` 引用，未发现实际 caller。保留或删除该 helper 属于单独维护债务；本片不将其算作已运行 native 路径，也不增加新启动 owner。

## 独立审核与交付边界

review agent 对 fixed2574 的已接受 Entropy 归档/控制审核为2400机械核对、0失败，31次归档 executable 定向执行；三项生产函数差异审核23核对、0失败、0实际测试。另对28个完整函数与相关 Foundation/cross-module 门审核185核对、0失败、0实际执行。后一收据为43580B，SHA256 `b15e2f1d1cb95a61e4c4e3d70bb268e2bf90848df42ea44bc5657543225e1351`。最新v3实际118列表另由独立reviewer核对134机械checks/0fail、0实际执行，收据17479B / SHA256 `747042e20395f9289247ed908ec0378530c92488b555a0ca73bd6709c1e2b356`；两组计数字段均为6/55/57。Root对跨模块源字节/完整函数/命中行与三份更正报告执行2457机械核对、0失败、0实际测试。初始核对器的visibility前缀、masked字串和nested line计数错误已排除，不称产品red。调用计数和跨模块表另以本次固定发布收据对账。

本有限覆盖交付只关闭原 boot-root ordinary local source/role 迁移范围。完整9/4 semantic source正例、唯一真实 producer与双 kernel、初始/runtime物理资源、seed终态/合法Wait/Close/D90、普通应用 admission与跨VM transport、两guest继续各自原change验收，原2.2/2.3/2.5和M1保持开放。

## 归档与磁盘

本次仅保存固定源码、完整函数、修正后的 census/历史 invalid 报告、Root 路径矩阵、独立审核和质量控制，不复制已归档 executable 或重新生成 Cargo target。归档 [20261007-b1-m1-local-consumer-coverage.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-local-consumer-coverage.tar.xz) 为764720B，SHA256 `35d7b6a47b60a1d1ed916a1ce91233e6c465918091911719cb2b61c8b203dab9`；341 regular members / 340 payload files / 18704713 payload bytes。所有成员逐字节回读并核manifest；两项strict OpenSpec及owned diff-check均RC0。未生成新Cargo target，可用磁盘约64GiB。旧 Entropy tar保持原hash；119错误标签由当前文档和v3新证据明确更正，不改写历史归档。
