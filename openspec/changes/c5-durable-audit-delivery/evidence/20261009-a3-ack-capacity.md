# A3 2.3b：Ack 基线容量失败闭包

本次只关闭 tasks 2.3b。普通业务高低水位、维护预留、两侧压力与 M1 仍开放。

## 实现与真实回归

原 Arena 以 `attempted_sequence - acknowledged_cut - 1` 计算 outstanding；原 ledger 却按零 Ack 基线核对 `capacity + 1`。例如容量3、Ack到2后，序号4/5填回窗口，下一次合法容量失败为attempt6，旧 ledger 会拒绝。

现只给原 `AuditCapacityFailure` 增加被捕获的 exact `acknowledged_cut`。Arena mint与revalidate绑定当前cut；原 ledger prepare、commit revalidate、published first-cause三个门用checked arithmetic核同一边界。既存首因描述当时失败，不依赖后续Ack；没有新权威、额度账、队列或公开凭证。

原窗口测试实际 create/withdraw/dispatch/cancel/Drain→Seal2→Ack2→release→create4/5→attempt6，核对fact容量3/cut2/attempt6。负例仅改变captured cut，不人工设置事件序号；Ack3后原fact失效。原ledger测试体分别走零基线容量1/attempt2及上述非零基线，实际核对prepare无效应、WaitCore唯一wake、first-cause、重复提交拒绝及后续RootLoss不改写首因。其他原zero-Ack fixture保留。

## 实际证据

| 项目 | 实际结果 |
|---|---|
| 完整 kernel-host-v20 / formal-m1 | 1250 passed / 0 failed / 4 ignored，1个真实执行binary已保留 |
| 源绑定 | 633项before/after/current一致；v19→v20只变动invocation.rs/boot_generation_ledger.rs |
| 其他三core组 | shared/services/packaging源码字节未变；沿用旧host19 proof引用，本轮未重复执行或复制旧binary |
| 原 RV64 producer-v10 | 20调用RC0；17个输出逐原Cargo receipt绑定并冻结 |
| 原 kernel call-depth gate v4 | RC0；11个直接inputs稳定，原块/AWK/预算保持，51个runtime roots全通过 |
| SYSTEM kernel bootstrap | 64272 / 65536字节 |
| generation exit / runtime上限 | 236720 / 507904字节 |
| 原 HS stack gate v10 | RC0；_start123552 / 131072，bootstrap trap0 |

同目录manifest与连续tar.gz.part保存完整清单。实施线程归档脚本验证连接SHA及每成员路径/type/mode/长度/SHA；独立复核结果另记。外部tool/compiler/rlib和旧core proof仅保留身份引用，archived_blob=false；私有key按原路径用于签名，未读取或复制到证据。

新native target v10在17输出冻结后清理1597711201字节，输出和protected firmware哈希前后不变。任务文本初次采用ASCII冒号导致准备断言失败，产品/test已采用并格式完成；随后修正中文冒号，host20源码未变化，诊断保留于adoption收据。

本轮没有执行新guest，未签署正式容量失败复合route或完整formal ABI；原源码route的前后二次Arena重核与future wake门保持。静态资源门不代签持续压力、maintenance reserve、NORMAL B3、完整A3或M1。

## 归档 v2 修正

v1 manifest 的 `external_references.native_target_cleanup` 误指 v9；归档 payload 内的 v10 清理收据正确。v2 将外部引用绑定实际 v10（清理1597711201字节，retained manifest SHA `e49f04f870ffbeaf35e4a88abe78460db7110618b7bd3fba21993f9481ea6dd3`），重新逐成员封存。原 manifest、part 与 runner 保留于外部 v1 evidence；原版本亦在提交 `5b405476` 中。产品源码未改，不重复运行测试或构建。
