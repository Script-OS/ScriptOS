# B1 M1 secret-bulk 依赖图消费

本片属于原 B1 2.2/2.3。固定基线 `295229edfc7d1aeee3158e9b4ebb1e1d0b9a8dd5`；开始修复前先记录实际消费矛盾，现仅完成子项 2.3.1。原 2.2/2.3/2.5 保持开放。

## 固定反例

同一 `M1WorkspaceBootPolicyProfile::check_local_roots` 要求每个 seed 的直接 Audit bit2，RawStore 另有 Block bit3、Entropy 另有 RNG bit4。实际九根 producer 的这两个 mask 分别为 12、20。原 `ManifestBootRootPolicy::allows_root_set` 在语义校验入口逐根要求 bundle mask 与 profile mask 全等。

原 kernel `raw_store_secret_bulk_windows_match_root` 却要求精确 Block-only mask8，`entropy_secret_bulk_window_matches_root` 要求精确 RNG-only mask16。两组约束的交集为空。RawStore 的 root index / EntryContract 会强制进入两窗口校验，空 bulk profile 也会拒绝；实际 Entropy source window 为 SystemSecret，不能用要求 Ordinary 的通用窗口门替代。

开始时的固定源码和实际 producer 合同证明两组条件矛盾，独立 review 收据 `target/os-review-20261006/b1-seed-terminal-contract-review/fixed-295-contracts/root-fixed-contract-review.json`：37729B / SHA256 `b6fd20189ddfba22afb1b9ec678f61b5d49c899863f98c0d3135624690e4bf4d`，固定六份源码与21段逐字节范围证据。后续运行 red/green 如下；没有把静态证明或 leaf 控制冒称完整 verifier 正例。

## 修复边界

原两 storage/transport predicates 只核其必需的直接 provider bit；完整 DAG 继续由原 Manifest policy 精确批准，M1 roster 的 Audit 边仍由同一 local profile 检查。原 endpoint graph 还核真实接口、queue 与到 provider 的依赖路径。无需新增 M1/C4 fallback、选择器或 graph owner。

root index / role / 原 EntryContract、来源、slot、interface/revision、rights、delegation、units、两 RawStore Secret 窗口、Entropy 单页形状、DMA 排斥和映射安全类均保留。Package/Assembler 走原 ordinary bulk 分支，Credential 不属 M1 roster；本片不扩展这些合同。

## 最终输入与因果控制

产品只改两个依赖判断。实际新增控制使用已提交的 [SYSTEM 九根工件归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-system-nine-artifacts.tar.xz)，1858248B / SHA256 `80e0d04b9dcbb0706b42d7c94854751069892bd7f0ba0fc2738c4a60fcf4a7b5`。提取 RawStore/Entropy 的 plan、image、handles、facts 共八项，逐项与该归档的 artifact-facts 对账；实际执行读取其中六项二进制 parts，facts 固定 RawStore owner[3,4]、Entropy owner3。原 machine factory 生成相同窗口合同，原 parser 与 plan/image cross-validation 后调用原 kernel bulk dispatcher。

最终新增的两项 actual 控制与最终 fixture 完全相同，只把两个产品判断恢复为 fixed295 的 exact8/16。测试模块之前的生产源码前缀与 Git295 逐字节相等；这是固定生产代码加最终测试增强，并非整个文件就是 Git295。实际 red 为0 passed、2 failed、0 ignored、RC101，两项均在 mask12/20 的 dispatcher 正例断言失败，非编译错误、缺文件或 parser 错误。实际 red binary 为49503704B / SHA256 `3c34d6ba0919713efb15179b0eaf377b7e39971b8aefc791ca33ce8102fe08a2`。

恢复两个 provider-bit 判断后，最终 M1/default whole-suite 的实际二进制分别显式执行这两项 ignored 控制，各2 passed、0 failed、0 ignored、RC0，共两项独立控制/四次执行。RawStore 在 dispatcher 内接受12，并拒绝仅Audit、foreign provider、接口漂移、Ordinary窗口和错误mode。Entropy 在 dispatcher 内接受20，并拒绝仅Audit、foreign provider、接口漂移和错误mode；安全类反例直接调用原 Secret leaf 拒绝 Ordinary。通用 dispatcher 原本还允许普通窗口，不能把它单独作为完整 Entropy artifact 授权门；完整 Manifest 精确冻结 plan digest，单独控制验证其 graph 与 plan-digest 漂移均在原 semantic verifier 拒绝。

既有 nonignored RawStore/Entropy 合同控制新增12/20正例及仅Audit负例，原窗口/来源/slot/rights/units/形状/安全类拒绝集保留。原语义有效两根 fixture 的 Manifest adapter 控制新增 dependency-mask 与 plan-digest 漂移拒绝；它是原 graph owner 的运行反例，不是完整 M1 SYSTEM9/NORMAL4 source 正例。

## 构建与来源

- 最终 kernel M1 全库：1159 passed、0 failed、2 ignored、RC0。
- 最终 kernel 默认全库：1058 passed、0 failed、2 ignored、RC0；两项 ignored 已按上述实际二进制显式执行。
- 原 `sos-kernel` lib、formal-m1、release RV64 JSON target 交叉构建 RC0；实际产物是 kernel library，尚非两份最终 kernel ELF。
- scoped rustfmt、diff-check RC0。全部 Cargo 使用 stable1.98.1 / nightly-2026-07-20、locked/offline、jobs2、incremental0；准确 argv/env/版本保留在 controls 与 logs。

最终 `boot_generation.rs` 为879482B / SHA256 `8551d7ad1815641ca7875fddaadf157718c4adf60a2b4cd99c9989f0cb95066d`。656个仓库源码/配置输入在完整控制前后冻结一致，其余输入与 Git295 相等。最终 target-state union 为72份 raw `.d`、177个独立 repository input、missing0；external 只保留摘要。这是实际 `.d` 与捕获时输入的关联，不是 process file-read trace。final binary 由各 Cargo 的实际 `Running unittests` 日志选取：

| 控制 | bytes | SHA256 |
| --- | ---: | --- |
| M1 host test binary | 49503704 | `d12a27c918e681ad378bbacaf48ffd27867af2dea31abf53f13a7353933e4d67` |
| default host test binary | 40846264 | `a76a46d5ffd5ebcfade477a54ca87ce6281f19dc45a81d601f1c23c3b2b74395` |
| native RV64 library | 22990056 | `abaabc2c7f64a88d516b7bdf7c56a98b46e3a983d4dc4bc8b57802197eb7c0d1` |

首次 actual 测试的未限定 `format!` 编译失败、首次 green 中对 Entropy ordinary dispatcher 的错误安全类断言，以及修正前的 red，均保留原源码/日志。编译失败不算因果 red；错误范围断言不算最终通过。将宏限定为 `std::format!`，按原分工把 class 反例限于 Secret leaf，再以同一最终新增控制重做 red、完整构建和 green。Luna 曾把 Root 编辑中的工作树误当固定Git295、误报旧Entropy已经provider-bit；Root直接 Git回读纠正，最终基线对账及实际 red 均不采用该结论。

## 未交付范围

没有运行完整 SYSTEM9/NORMAL4 semantic source 正例、实际双 kernel、MM ordinary adapter 或 guest。PM/MM/raw/Entropy等真实工件 parts 的局部接受，不替代完整 producer/Manifest/source/handoff、唯一 provisioning、运行预算与动态资源。原 M1 MM ordinary operations/Assembler routes 仍在原2.3开放接线项；原2.5的 authenticated terminal/health/Wait/Close/局部与后续整代D90仍开放。本片没有另增启动、graph或清理owner。

## 归档与清理

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-secret-bulk-consumption.tar.xz)为49741580B / SHA256 `d28e3f39235296e3c74aaa48bd52ff38f2cd6a2d3e8e2749864a05fb0b0646cf`；1007个 ordinary members、1006个 indexed payloads、341842232 payload bytes。逐成员 bytes/SHA256 和 archive-manifest 精确回读一致；该 manifest 排除自身、外部本说明及 tar。

清理前保留上述实际 binary/library、完整日志、源码、dependency inputs 和八项 actual fixture，仅删除本轮 `/tmp/scriptos-b1-m1-secret-bulk-target-20261006`：723 files、748139546 logical / 784146432 allocated bytes（约748MiB），清理后磁盘可用61GiB。APFS snapshots/shared allocation的物理回收量不保证等于allocated统计。未删除foreign target、review目录或用户文件；host fixture部署/trust不代签机器批准。
