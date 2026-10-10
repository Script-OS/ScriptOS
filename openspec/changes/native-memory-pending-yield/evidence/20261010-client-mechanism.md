# Native memory Pending Yield 有限修复

## 实施与验收

仅 canonical provider Pending 使用 ClosePending→原Invocation成功Close→一次独立Yield poll→原Clock。原请求、high-water、outer end、query guard 与descriptor重放保持。Kernel Yield拒绝不能进入Clock/Start；noncanonical返回仍Poisoned；Unknown/Unavailable/transport不增加Yield。Pending的ClosePending/Yield不进入definitive终态Close allowance，业务64次轮询未扩展。

- 原Host：`cargo test --offline --locked -p runtime-native --lib --features c4-memory-import --message-format=json`，58 passed / 0 failed / 0 ignored，1个实际Running测试二进制3,464,208 B；全程Source646稳定。
- RV64：原nightly-2026-07-20、`targets/scriptos-rv64.json`、no_std build-std、原COMMON_FLAGS，runtime-native lib/C4-memory check RC0，8.0602195秒，Source646稳定。此项是编译检查，没有linked Entry或Guest运行声明。
- 完整保留独占target的257文件172,108,161 B，逐文件bytes/SHA/mode复核后仅清理该target。原Host实际二进制与Cargo artifact对应。
- 归档927个原成员，完整流读取逐成员SHA/mode/bytes和gzip CRC/EOF校验；两部分共57,864,081 B。具体原命令、stdout/stderr、source646、实际测试二进制与全compiler payload见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/native-memory-pending-yield/evidence/manifest.json)。manifest SHA256：`3251bbbec1d54355988004275947f2e7d560672b8366e5667afee536caac27e8`。

新控制覆盖精确Close失败保留handle、Yield拒绝不重发、同请求/guard/48B descriptor/固定deadline、malformed Yield冻结、Yield后Clock epoch变更；原outer end到界、Unavailable/transport与64次终态预算控制继续通过。

## 证据边界

Source646是当时共享R的上下文快照，含未提交C5 Assembly 2.1h。这个有限change只接受runtime-native客户端与本门实际消费的依赖；未提交Assembly文件不在本commit内，不由Host58或RV check验收。

Native57的旧严格重启仍FAIL；公开诊断确认原key-unarmed分支，但不能签定Entropy未seed的深层原因。修复后的新签名Native、首次启动、同盘重启与实际NoChange仍归C5原2.1h。DegradedNoEntropy本地内存与key gate冲突独立立项；此处不改变熵或key authority，不承诺永久无熵能启动。

归档reader-v1因假设retention receipt含target_absent字段而在归档前RC1，未写archive；原body保持。fresh v2按实际PASS_RETENTION_AND_OWNED_CLEANUP及目录不存在检查并完成以上归档，不改写v1结果。
