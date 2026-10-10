# B3：受保护的 Ready provider publication 观察（2026-10-07）

## 本片范围

承接 `ac358b99` 的受保护实例查询，完成原 B3 3.1.3：SYSTEM 的实际 Package/Raw provider 从原 Ready、Lifecycle、HandleTable 和 Endpoint owners 投影 publication，沿原 private function3 送入原 HiveBase local owner。查询页硬切 version2，OwnCall request 仍为独立 version1。没有新增 registry、proxy Process、gateway daemon 或 in-flight owner。

这些是可陈旧的 protected observations。完整 Wired payload queue、机器/装配 export/import 许可、remote caller admission、receiver-local Invocation/Reply/Buffer/Handle mint、两侧独立预算/Audit、terminal/cancel/ack、unknown/peer death/D90 和真实两 kernel RPC 继续原3.1开放；不关闭 B3/B4、完整 SYSTEM9/NORMAL4 producer、物理资源 freeze 或 guest 验收。

## 原 owner 接线

- SoS 原 interrupt-disabled idle gate 从原 provider materialization receipt 读取实际 process 和 Lifecycle StartFact；原 ledger 共同核 authenticated M1 SYSTEM source、exact local workspace/kernel generation/revision、Active、started receipt/StartFact、原语义 role 和 Ready bit。Ready 来自原匹配 ReadyContract 的提交，不能从 wire 再造。Package/Raw 的原 canonical provider handle、route、provider、interface/revision/op-set/package/workspace 均复验，然后由原 Endpoint owner 投影 Published policy seal、epoch、incarnation 和 Live provider identity。缺失、pre-Ready、Unhealthy、死亡或漂移产生空槽。
- `EndpointAdvertisement` 两个固定槽为 Package/Raw，每槽160B；空槽全部零。opaque export generation 编码原 Endpoint generation/slot，仅作为 source incarnation 数据，不能在接收方转换为 ObjectRef。provider identity 是原 SealedCaller 的只读投影，不重建 foreign/local SealedCaller。Package3/Raw511 subset 只说明 codec 支持范围，不证明 policy rule、调用 grant 或 Raw domain。
- 原 HiveBase 从 stopped execution 的 workspace/root/hart 选 local owner；先核原 Published、Bound/Frozen、Entered/backing 和完整 InventoryBound member，再核 whole request。SYSTEM 可提供两个观察，NORMAL 非空拒绝。所有可失败的验证及 reply 编码完成后，原 local handoff 才替换自身 observations。peer 仍须满足原同 parent/source tuple 和独立 instance 门。
- 初次 InventoryBound 查询送空槽。后续 reply exact echo whole local offers，peer offers 绑定 peer instance。下一次成功 exchange 可撤回空槽；source whole owner 失效时 paired 查询不可用。本片没有即时 provider-death 撤销保证，任何后续 RPC 必须重验当前原权威。
- 原 boot adapter 清旧 peer cache 后才查询；unavailable/失败清观察。原 `PendingUncertain` 继续阻止覆盖 resident exchange，完成的 `AuthenticatedRejected` cache 保留。base request、resident sequence、MM journal、unknown promise、预算与退款不变。无业务请求发送。

canonical layout 和生产接线边界见[协议§6](../../../../docs/interfaces/kernel-abi/local-workspace-channel-v1.0.md#6-受保护的实例与-publication-查询-v2)。

## 实际验证

| 控制 | 实际结果 |
|---|---|
| shared `machine-generation,c4-memory-import` lib | 345 passed / 0 failed / 0 ignored，RC0 |
| shared `boot-handoff` lib，private 扩展关闭 | 318 / 0 / 0，RC0 |
| SoS `formal-m1` lib | 1209 / 0 / 4 ignored，RC0 |
| SoS default lib | 1080 / 0 / 4 ignored，RC0 |
| HiveBase compact host data harness | 23个原数据 item + 原 source tests；9 / 0 / 0，compile/run RC0 |
| 原 JSON RV64 HiveBase/SoS 两库 | 两个 actual library artifact `fresh=false`，RC0 |
| OpenSpec/格式 | `openspec validate c5-normal-workspace-runtime --strict`、`git diff --check` RC0 |

新增14项控制：shared6核双槽 roundtrip、exact echo、request/unavailable peer 禁止、空槽所有字节、错误 service/mask/identity/instance、reserved 和失败 encode 不写；SoS3核 Ready/source/StartFact/instance/role/Active，1项核实际 host Lifecycle BootStartCommit 和 registry-issued boot Endpoint publication，2项核 adapter exact offer/撤回/失败清观察/原缓存不变；HS2核 exact SYSTEM member 替换/空槽撤回、NORMAL/foreign owner 拒绝。

三个 ledger 控制明确使用 synthetic state fixture，不冒称 native authenticated source/Live boot。Endpoint 控制实际经过原 boot StartCommit、publication permit 和 Live registry，核 queue/reference/wait 不变及 provider_died 拒绝；它只执行 Endpoint/Lifecycle 半侧，不是原生产 Ready/source 组合门。adapter 用 FixtureTransport。HS harness 按原 source 精确提取23个 item，原 pair tests 通过 path 直接引用冻结 source；原 item 的行/列/长度/SHA 与 harness 中字节由实现侧和 reviewer 各自复核。harness 不执行 native HS stopped-kernel owner/trap/backing/VM。

review agent 在 NoCargo/NoRustc 下独立执行全部14项 exact，每项实际 RC0、1 passed、0 failed、0 ignored。实现侧重新读取实际 stdout/stderr，复算 binary 前后与全部667份冻结 input，验证23个 HS 原 item 的真实 bytes 和 LLVM 原输出，再复制完整有限报告/receipts/原 inputs/二进制。报告 `root-review-v1.md` SHA-256 `4b0012e7f5042d9c128e2c1ca3a9060d6a3c7ca86fe154e1be26735a2e6a7d31`；暂无新确认产品缺陷。当前生产 Ready/Endpoint/source composite 只由 native 编译及分层 host 控制覆盖，没有联合 native/guest 执行证据。

## 输入、开发失败及 native 边界

最终生产与测试 Rust 为冻结 `source-v2`，667份声明输入逐项 SHA 保全，11个当前 owned Rust 与其 bytes 全等。最终协议/tasks 文档在 v2 后补全，另存 `final-owner-docs`；不能将 v2 中较早文档倒签为最终文档。source map 不冒称包括 registry/工具链全部文件。实际 argv、env、Cargo JSON、stdout/stderr、98份原 `.d`、host/native binary 与 compile/run receipts 均保留。

原 toolchain 为 `nightly-2026-07-20`；独立 target、incremental=0、jobs=2、offline。native 使用 `targets/scriptos-rv64.json`、`-Zjson-target-spec -Zbuild-std=core,compiler_builtins -Zbuild-std-features=compiler-builtins-mem`，flags 为 `-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no`；features 为 `sos-kernel/formal-m1,hivebase/formal-boot,hivebase/c4-memory-import`，release/lib，两 actual artifacts 非缓存。

开发 source-v1 shared 编译 RC101：新 fixture 在 shared 自身 crate 错用 `shared::` path，改 crate-local path 后 v2 通过；原错误诊断与输入保留，不宣称产品运行因果 red。HS harness 拼接前的 scratch 脚本在 compiler 前因 path 语法匹配失败，只属工具转录，没有编造失败编译 receipt。本片没有重试不支持 macOS host SBI 寄存器的 HiveBase 整 crate 测试；harness 与 native 两库证据分别陈述。

实际 LLVM 原 rlib 局部帧：HS `dispatch_exchange`54,976B（旧54,272B，本片增加704B）；SoS production refresh1888B、Ready helper1200B、adapter1392B、boot wrapper16B、Endpoint advertisement496B。reviewer 从保全的 actual native libraries 独立读取得到相同结果，RC0。局部帧不能证明完整 canonical ELF、assembly/callgraph、sret/悬挂 HS 前缀、indirect/recursive 与 Wired 闭包；原 BSP128KiB/secondary16KiB 不作为完整栈验收。本片没有 linked boot/kernel ELF、完整 stack verifier 或 QEMU 双 VM 运行。

## 保全与磁盘

[复验工件](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b3-protected-provider-advertisements.tar.xz)：39,796,664B，SHA-256 `7781b62ec0eb7f66fbf3ffa90be1955bd8ec452b197656695efef8d55d36903f`。2275个 payload 成员、1352个内部 hardlink；逐个 actual member bytes/hash/mode 与前向已核 link target 验证。manifest SHA-256 `25bddc0e85e7f76eb9b1d448e891d0318fb2f4b20fd8a358b4c78b0e54d5440a`。

archive 完整验证后删除本片 `/tmp/scriptos-b3-advertisement-target-20261007`：1010个文件、876,266,847B（约835.7MiB）；与保全 inode 无交叉，删除后所有 payload bytes/hash 仍相同。保全目录 `/tmp/scriptos-b3-advertisement-evidence-20261007`；实际 cleanup receipt `/tmp/scriptos-b3-advertisement-cleanup-20261007.json`，清理后可用18,624,544,768B（约17.3GiB）。其他 target/review 目录与 foreign WIP 未清理。

主要 binary SHA-256：shared `17b79401f5c1b894fb0847b28c67e05d0e48375134c78745d7f81d718c7708f0`；M1 kernel `d7c67a983bb32b2667fe25a76bd5f996da869d00cc52c0eaf1579597400816fd`；HS data `ff9b7bb5ba9a638d0d6200177e9dd5ecae019b780178e0ac8c53151ea76333da`；native HiveBase rlib `e0f9a89c6d23cf8058735985a3b0596aeb8d0afeba53342fb51f208afe51e44c`；native SoS rlib `36c3be02e9923c976fc98b32aa4d49455032f22f19b5c701e8cdecec1fbaf766`。其余 actual bytes/SHA、独立14项控制与全部原命令见工件。
