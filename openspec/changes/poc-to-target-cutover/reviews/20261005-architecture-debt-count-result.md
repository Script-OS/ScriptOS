# 架构债务计数阶段独立复审（2026-10-05）

确认一个独立 P2：原扫描已成功且存在超限命中时，后续计数错误仍能令 default 与 `--expect-zero` 返回成功。按 task/spec 与生产调用边逐项核对如下，限定立项 [architecture-debt-count-result-integrity](../../architecture-debt-count-result-integrity/proposal.md)。本轮只审计和立项，没有修改 checker 实现。

| ID | Task/spec 接点 | 证据与结论 |
|---|---|---|
| CR01 | P0-C / default | 基线只许下调，真实计数大于原limit须拒绝；process_context原limit为0，本轮未改阈值。 |
| CR02 | C6/C7 / expect-zero | 全部类别limit为0，成功必须来自完整扫描和有效计数；不能用空输出或错误输出0证明债务消失。 |
| CR03 | 已完成扫描错误传播 | 原rg的0/1/其他状态区分仍在；本轮真实rg确实发现一条ProcessContext，缺陷在其后的计数。已完成项目不被重新判为未实施。 |
| CR04 | 已完成观测范围对账 | PID/raw两类分类与原baseline保持字节；fixture只使用未分类的process_context，反例不依赖排除名单。 |
| CR05 | 原计数 / 状态 | checker第148–150行的printf/wc/tr管道只暴露最后tr状态；wc返回2但tr成功，赋值整体成功。外层set-e不能恢复wc失败。 |
| CR06 | 原计数 / 空结果 | 第164/167行条件比较收到空值，打印integer expression expected却进入DEBT；FAIL保持0，最后报告通过。仅校验数字还不能拒绝错误且输出0的另一对照。 |
| CR07 | 有匹配正向控制 | 同源checker+原baseline+真实rg/wc，ProcessContext仅一条命中，default/zero分别RC1，current1/limit0 REGRESSION。 |
| CR08 | 空输出错误 | 同一命中，仅以受控wc shim返回2/空stdout；default/zero均RC0、count为空，zero仍打印architecture debt is zero。原stderr保留注入错误及两条条件比较错误。 |
| CR09 | 有输出错误 | 同一命中，wc shim输出0后返回2；default/zero均RC0、current0 CLEARED，zero仍打印architecture debt is zero，stderr保留注入诊断。 |
| CR10 | 正常空输入控制 | 换为不命中任何类别的Nothing，恢复真实wc；default/zero分别正常RC0且无stderr。修复不能把正常无匹配变成失败。 |
| CR11 | formal verifier / 消费边 | 同源verify-formal-abi.sh第2998行直接调用checker；随后才打印host/cross/ELF/debt passed并进入签名raw段。错误RC0无法向set-e调用者报告计数未完成；本轮没有执行整个verifier、签名或guest。 |
| CR12 | 范围与后续任务 | 新change只改原计数阶段及外部验证；不更改pattern/scope/分类/baseline，实际债务仍由完整门判定。formal profile的3项和legacy block的4项仍open；B1/F1与普通登录/shell/app-deps不由本轮fixture验收。 |

原 checker SHA256 为 `6d8a81a1e894934b5d9b9813ba92b61dc8d222675600240ce6f6d8a0ac49de6f`，baseline 为 `1aab9ca4d69e77699e1591eb212fec333e38aca3dbec49f3bd82842dd89a4fb9`，均取固定提交 `3fd9572435f811c7d1c58ac5418abcf6add34934`，冻结时与工作树字节相同。共8次实际checker执行：两次超限控制、四次计数错误、两次空输入控制；不是8个OS/guest测试。

完整原输入、shim、argv/cwd/RC/stdout/stderr和成员哈希见[独立原始收据](../../architecture-debt-count-result-integrity/evidence/original-count-result/README.md)。shim是确定的宿主故障注入，没有声称本仓库当时实际wc故障。当前真实808/800、624/610仅引用先前观测范围项目的收据，本轮尚未重新运行真实门，不能把历史数值说成新结果。

后续按实际未交付consumer与权威spec推进，避免重复重做已完成的局部修复。此次未执行Cargo/QEMU/签名，不产生编译残留；整体OS审计继续。
