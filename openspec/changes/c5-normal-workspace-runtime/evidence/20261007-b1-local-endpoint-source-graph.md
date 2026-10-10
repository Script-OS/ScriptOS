# B1：approved source 的本地 Endpoint 图核对

## 原范围与固定反例

本片细化原 `2.2/2.3` 的真实 source/grant 一致性门。基线是 `56d9076993d4d4bd2ee2f88a159df8425439fab5`，没有改变 NORMAL4/B3、完整 producer、资源 freeze 或 guest 的完成状态。

原 `validate_approved_local_bundle` 核四个 root objects 的批准摘要、解码字段、PM permits、依赖表及 publication kind；`EndpointClient` 只匹配 `None` publication。它未核该 client 在同一个 bundle 内是否有 provider。kernel 原 `verify_boot_root_plans` 和 `validate_endpoint_graph` 已在运行前拒绝无效关系，因此本片修复 host 生产入口的假接受，不声称原 kernel 误授权。

新反例通过原 root/profile/Manifest/source API 重新批准句柄计划与 topology，不是修改 object bytes 后沿用旧摘要：SYSTEM root 2 有 exact key/interface/revision/queue provider，NORMAL root 3 请求 NORMAL root 2 的同 key；NORMAL bundle 内没有这个 provider。原公开 `encode_approved_m1_boot_source` 实际返回完整 `Ok(source)`，测试预期拒绝而 exit 101。两 bundle 即使 key 相同，也不能相互满足本地 EndpointClient。

## 实现

- 原 `shared::boot_root` 提供同一个 authority-free `validate_boot_endpoint_graph`。原 kernel 的唯一 key、同 provider contract、传递 StartAfter ancestry 校验移入此函数；同时包含 kernel 原语义前段的 provider-own、client 本地 bounds/self 门。
- 输入是只能由受检 parser 构造的 `BootBundleView`；parser 已限制 root 数、dependency indices 与无环性。临时 DFS 的两个数组仍按原 `MAX_BOOT_ROOTS` 有界；没有 allocator、缓存 owner、publication 或 grant。
- 原 kernel wrapper 映射回原 Bundle/RootPlan/duplicate/missing/contract/dependency 错误。原 authentication、machine policy callbacks、typed producer、publication、生命周期和资源门继续由原消费者执行。PM genesis 保留原 ancestry 例外。
- approved M1 encoder 在完成本地对象、PM、publication 与 dependency 原核对后，调用同一函数；拒绝仍使用原 `ApprovalMismatch`。

没有增加 peer source kind 或导入代理，也没有把 SYSTEM provider index 编成 NORMAL 权限。NORMAL Assembler 的本机 imports、真实服务/普通 launch 与 B3 transport 继续原任务。

## 控制与结果

所有 Cargo 使用项目 pinned nightly `1.99.0-nightly (9f36de775 2026-07-19)`、locked/offline、独立 target、incremental=0、jobs=2。每次运行均保存 exact 660 个 repo/build inputs、原 Cargo JSON、stdout/stderr、RC 和运行前后输入相等记录；不是 hermetic 文件读取跟踪，外部 registry/sysroot 由工具链和 lock 描述。

| 控制 | 原 source snapshot | 实际结果 |
|---|---|---|
| 旧生产代码，NORMAL missing provider | `source-red-v1`，仅加入测试 | 1 failed，RC101；实际 `Ok(())` |
| 同一旧 binary，公开 source 反例 | `source-red-v1` | 1 failed，RC101；实际 `Ok(source)` |
| 单因素：只删除 host shared gate 两行 | `source-causal-v2` | 公开 source 反例 1 failed，RC101 |
| packaging 完整 lib | `source-final-v3` | 171 passed / 0 failed / 16 ignored |
| shared 默认 lib | `source-final-v3` | 245 passed / 0 failed |
| M1 kernel 完整 lib | `source-final-v2` | 1194 passed / 0 failed / 4 ignored |
| kernel 默认 lib | `source-final-v2` | 1078 passed / 0 failed / 4 ignored |
| 原 JSON Native M1 SoS release lib | `source-final-v3` | RC0，原 Cargo artifact `fresh=false` |

三个新测试分别覆盖 SYSTEM/NORMAL direct 与 transitive provider 正例；两 VM 各十类 reapproved 拒绝（缺 provider、foreign index、自指、provider owner、duplicate key、错 key/interface/revision/queue、缺 ancestry）；公开 source 跨 VM 假匹配拒绝及 NORMAL 自己有 provider 时的成功编码/完整 source 读回。

红控制只实际执行上述 missing/public 反例，不把其首个失败扩大为二十种基线反例均已执行。`source-final-v1` 的测试变量替换 E0425 失败保全，不计为通过。v2 修复此测试错误后完整 packaging 已通过；v3 只增加公开 API 的 local-provider 成功对照。三个 production Rust 在 v2/v3 逐字节相等，两 kernel suites 的精确输入仍是 v2，不声称它们重跑于全文件 v3。

### 留存 artifact identities

| artifact | bytes | SHA-256 |
|---|---:|---|
| 旧 packaging test binary | 10484984 | `aaa26102f0a9a8bb9f085e431e2fcfc43ad750b2ffb843863e46e9a6a66ed6b5` |
| 单因素 packaging test binary | 10485320 | `a7ff4685d7210bec9c08db85a5b272f71a8acd9cf8c0b28cfc77acd30d85b869` |
| 最终 packaging test binary v3 | 10509144 | `4cad8cd72d8c8672af589b43fdc4f499e0d437c9f72cce296cfec086913647f8` |
| M1 kernel test binary v2 | 54203800 | `e81f61f917aa53d1153af47941bc95339e045232410125286ca7ef6b88dbbfca` |
| 默认 kernel test binary v2 | 44011576 | `cce6a19ac4eeb4e7efe26e3bcde311cecc49039beabe4503113047cab244b415` |
| Native M1 `libsos_kernel.rlib` v3 | 23178056 | `f2f181d68098d1bfe604c6f26c1def19a53fcbfd12bd3245d7b436ad9ede4eb9` |

Native 编译沿原 `targets/scriptos-rv64.json`、build-std core/compiler_builtins、panic=immediate-abort、emit-stack-sizes 与 no jump-tables recipe。只交叉编译库；没有执行两 VM、测量完整 native stack、生产 NORMAL4 或验证 Wired transport/物理预算。

## 证据与磁盘

[冻结归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-local-endpoint-source-graph.tar.xz)保存五阶段 source、原 graph、脚本、测试 binaries、Native rlib/rmeta、Cargo dependency/fingerprint metadata、原输出与逐文件 index。归档 payload 全部按实际 bytes/hash 验证；hardlinks 仅指向归档内部。

最终归档 34725268B，SHA-256 `841ee0eca91d4ea19276346b232995c6346053c21154ba0446fb8ff08a4f04c4`。共 3849 个 payload：1219 regular + 2630 internal hardlinks；每个 payload 的 bytes/SHA 已核对。index SHA-256 `2f2159ba35ffa03be6290fd051403ffdc897f26682117b07b5174ac7100b1b84`。

先验证留存归档，再清理本片唯一 target `/tmp/scriptos-b1-local-endpoint-graph-target-20261007`：删除978文件、948221020 logical bytes；target 已不存在，证据与 target 无 inode 交集，原证据 payload 未变化。没有清理其他项目或共享 `target`。最终归档另含 `logs/owned-target-cleanup.json`。

四份最终 Rust 与 `source-final-v3` 相等，具体 SHA/bytes 在 `logs/final-owned-source-equality.json`。资料明确使用 synthetic、重新批准的 host 构造输入；不以 root count 推出真实 grant、实际 NORMAL artifact 或运行授权。
