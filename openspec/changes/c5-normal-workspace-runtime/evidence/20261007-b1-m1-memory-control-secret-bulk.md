# B1 M1 MemoryControl secret-bulk 消费修复

起始固定 Git `1de092ebfb05d1a4d4e90c2e79dbda85b0323554`。原 2.3.1 已验收 BootGeneration admission 叶，当前独立子片 2.3.1.1 补齐原 MemoryControl runtime 叶，现已完成。2.3.2.2 MM 路由仍 Pending，2.2/2.3/2.5 总项继续开放。

`MemoryControlAuthority::exact_raw_secret_bulk_owner` 与 `exact_entropy_secret_bulk_owner` 仍比较旧 dependency mask 8/16，拒绝 machine-approved SYSTEM9 的 Raw12/Entropy20。实际 `publish_bulk_buffer_window_inner` 与 `validate_formal_mm_bulk_result_proof` 共用 `derive_bulk_provider_mapping_for_binding`：Raw 直接返回 OperationDenied；Entropy 失去 Secret leaf 匹配后调用原通用 `derive_bulk_provider_mapping`，该 helper 明确拒绝 SystemSecret，返回 InvalidDescriptor。此为有前置门条件的 runtime consumer 源码反例，不是 guest 观测或授权绕过。

本片只把两处叶级精确 mask 改成必需 Block/RNG 直接边；完整 DAG 仍由原 Manifest 批准。sealed profile/owner index、blueprint role/Raw entry、policy digest/count、私有完整一页 Secret mapping、provider/interface/revision/operations、WriteTransferred、live StartFact/layout 与原 custody 不改变。旧 Raw unit fixture 的“额外 RNG 边”拒绝归完整 DAG 层，不能继续作为叶级否定条件；缺直接 provider 边仍拒绝。Entropy 的错误 Ordinary class 必须区分叶级拒绝与原通用 Ordinary 分支，不把其既有 OR 分流声称为封闭 Secret 类门。

## 已交付控制

新增两个 ignored actual-input tests 消费已捕获 SYSTEM9 的 plan/image/handles：实际 image 字节校验、Secret ZeroedPrivate 一页、read/write/非 execute、零 guards 与原 endpoint provider source/interface/revision。测试使用原包装 typed profiles 与明确的 Raw12/Entropy20 policy blueprint、private sealed binding、mapping identity 和 host lifecycle fixture，再调用原 `derive_bulk_provider_mapping_for_binding`。Raw 两页属性实际等值，测试将 profiles[0] 的属性用于两个 profile；它没有逐页真实 resident 绑定或完整 MemoryControl publication。provider 由原 host BootRoot lifecycle 启动，owner/mapping/activation 是测试前置，不能拼成完整 M1 发布通路。

新控制实际覆盖直接 provider 边缺失（保留 Audit）、ReadBorrowed 错 mode、错误 interface、Raw 错 Ordinary 类与 Entropy Secret leaf 对 Ordinary 类的否定。Entropy 原 generic Ordinary 分支仍允许 Ordinary，另作原行为正例。CustodyLatent 是派生 mapping 的结果形状；这些 mode 控制没有执行 CustodyAuthority 事务。既有 Raw/Entropy drift tests 保留 profile/role/entry/provider/route/mapping 等原门，完整 Manifest 控制继续拒绝 graph/plan-digest 漂移。

因果 red 保持同一最终测试 module、fixture、周边生产及调用者，只将两处依赖判断恢复为固定 1de 旧 equality；反向恢复后的整个 production prefix 与 fixed 1de 逐字节相同。真实执行为 0 passed / 2 failed / 0 ignored / RC101：Raw OperationDenied，Entropy InvalidDescriptor。初次 test-only std import 缺失导致 E0433、未执行测试；该编译失败保全单列，不计为产品 red。

最终 M1 suite 1163 passed / 0 failed / 4 ignored，default 1060 passed / 0 failed / 4 ignored；各两个新 ignored control 通过实际归档二进制显式执行。两个配置共 10 次定向执行（2 个新控制 × 2，加 3 个既有控制 × 2），每次 1 passed / RC0。原 `targets/scriptos-rv64.json`、nightly-2026-07-20 formal-m1 release kernel lib 构建 RC0，保持原 codegen；它是库，不是两份最终 local kernel ELF。scoped rustfmt、diff-check 与两项 OpenSpec strict 通过。

656 项 repo 输入前后冻结；foreign code 精确 fixed 1de。最终 72 份 raw depfile / 1036 项 normalized union，red 49 / 521；各含 177 项 repo 源，missing 0。外部文件仅 hash，depfile union 不是进程文件读取 trace。最终 MemoryControl 源 240675 B / SHA256 `fc3a9dd927ecb2c95c164b68af788d364f3665edc0320f0e37848c5b19aa5088`。实际 M1 test exe 49608344 B / `3c3767e069a5a1a4b17fa0c7cea7c88c1bcd1897188290513a4b659b78b95587`，default 40965432 B / `5ca321cae2bc426d99005a28b7d8e3ab5979870e617acb705d092003411e707d`，RV64 lib 22996536 B / `69991e1e99f1e40ab2c874c33767b8a0a204bf36118ee8d66985e236301073fd`。

固定旧独立审计收据 50819 B / `62e653c556802f90eb7611a9d3039f249c7b688ff6c9d95bdbadb2c20383580a` 与八份 actual producer parts 均保全。自己的 `/tmp/scriptos-b1-m1-memory-control-secret-bulk-target-20261007` 已删除，723 文件、748890499 logical B / 769208320 allocated B（约 734 MiB），删除前保全源、日志、actual exe/lib/depfile。没有删除其他 agent 的目录。

[逐成员 manifest 与完整二进制证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-memory-control-secret-bulk.tar.xz)只验收这个 runtime leaf 子片。完整 published MemoryControl/root/custody、实际两 kernel/guest、NORMAL4 producer、资源 freeze 与失败闭环继续沿原任务；2.3.2.2 本次只记录待办范围，MM 产品代码没有改动，2.2/2.3/2.5 总项保持开放。
