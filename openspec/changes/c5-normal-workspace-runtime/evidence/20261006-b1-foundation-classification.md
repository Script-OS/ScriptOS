# B1 2.5.1：原 policy / semantic / blueprint 保留 Foundation 分类

固定父提交 `9a5f46865753e9a9bb612f684d5ba693ff0cc5b6`。本片对应 D139 §2.1 与原 B1 2.5 的 machine-approved 分类前置，产品只改 `boot_generation.rs`、`formal_bootstrap.rs` 和原 `formal_bootstrap_tests.rs`；不新增启动、健康或清理 owner。

原 `FormalKernelBootInput::M1Local` 通过 `ManifestBootRootPolicy::new_m1` 调用同一 `M1WorkspaceBootPolicyProfile::check_local_roots`，只接受已批准 SYSTEM9 / NORMAL4 的本地 profile，再固定 PM/MM/Audit 的 Foundation mask7。M1 placement、stack/table、私有 SourcePresented 的 VM/workspace/epoch、实际 local source/对象 digest 与 canonical object order 门继续由原 bootstrap 路径核对。分类不读取 PM argv、运行期包名或 role 字符串。

原 `BootRootPolicy` 必须明确提供分类；原 root-set policy 接受后，semantic verifier 拒绝缺失、零或超出 rootset 的位。该 scalar 在原最终 transaction storage 中逐字段写入，沿原 source-lease 校验及 blueprint 派生保存；派生还拒绝移除实际 PM 或 MM 的 Foundation 位。`root_is_foundation` 拒绝 rootset 外及位宽外 index。原 single-kernel adapter 的 all-root 分类用于现有独立 C3/C4 test generation，本片没有运行期兼容协商。

## 实际控制与范围

最终字节上的 host `sos-kernel --lib` 串行测试：

| 配置 | 实际结果 |
| --- | --- |
| `formal-m1`（含 C4 import） | 1159 passed /0 failed /exit0 |
| default | 1058 passed /0 failed /exit0 |

新增3个 distinct test functions：

- `m1_compiled_policy_classifies_only_its_checked_local_foundation`：SYSTEM9 / NORMAL4 adapter 都返回 mask7，rootcount 漂移、另一侧 selector、epoch0、seed 缺 Audit dependency 被拒绝；原 single adapter 保留实际 count 对应的 all-root mask。
- `verified_foundation_classification_survives_the_original_source_projection`：现有语义有效三根 fixture，经原生产 `prepare_verified_boot_generation_source_into`，mask3 /7 都保存到原 blueprint，实际 PM/MM 位保留，root2 分类不同；3/16/max index 均拒绝，原 bundle digest/source lease 不变。
- `verified_foundation_classification_rejects_missing_unknown_and_coreless_masks`：原语义有效两根 fixture 对 None/0/bit2/all16拒绝；仅 PM 或仅 MM 的 mask 可进入 semantic 校验，但在原 by-value 和 in-place source 派生入口都被拒绝，不发布 source。

同一新测试在两配置重复执行不合计为更多 distinct 控制。SYSTEM9 / NORMAL4 bootstrap fixture 缺完整 semantic verifier 所需的初始内存交接/控制句柄等输入，因此 adapter 测试与三根 source 测试分别说明其边界，不能合称完整 M1 两侧 verifier→resident 生产链路。

RV64 `scriptos-rv64.json` 原 `sos-kernel --lib --features formal-m1` release build 通过；使用 nightly-2026-07-20、原 immediate-abort / stack-sizes / no-jump-table flags 和 `-Zjson-target-spec`，actual Cargo JSON 保留。产物为 **library**，不是两份实际本地 kernel ELF，也不是 guest 验收。`rustfmt --check` 与 `git diff --check` 均 exit0。

## 固定输入、工件与清理

656项仓库输入在最终控制前后 hash 全等；未改源码与固定9a5逐字节相等，3项产品与 final-source 快照相等。127份 raw `.d` 是独占 target 的最终状态 union，规范化相对路径后保留177项 unique repo inputs，missing0；external inputs 仅 hash。这不是 process-level file-read trace。实际 host 二进制从最终两个 Cargo 日志的 `Running unittests` 精确选取，排除初始构建残留。

| 实际工件 | bytes | SHA-256 |
| --- | ---: | --- |
| M1 host test binary | 49462520 | `2f28ae1847cb109b64b1903f7016aaec326c0d32d1e6f57804d35a0894560b33` |
| default host test binary | 40788968 | `6abd4fbf479fb815d1c0013e37d3713b5156d182a6ecad0e23bf43375173618a` |
| Native RV64 kernel library | 22989844 | `a11a85aeacca013e7aeeeffa8a3f31292ada5b0aedb3948c0b001deac2974837` |

初次 `cargo +stable` 被当前非 rustup cargo 拒绝，随后使用实际 rustup /绝对 toolchain；初始 format diff、未规范化 `../machines` 导致的封存拒绝和误把4份历史 host binaries 合计导致的封存拒绝均保留并排除最终控制。最后仅重新封存已成功且 source-before/after 一致的控制与实际日志命名的工件，未把 capture-only 当成再次执行测试。

保留 actual executables、library、logs、compiler inputs 与 `.d` 后，清理本项唯一 `/tmp/scriptos-b1-seed-failure-kernel-target-20261006`：1306 regular files /1338130432 allocated bytes（约1.25GiB）。APFS实际物理回收不保证；清理后 Data 可用约46GiB。

仅关闭分类投影前置 `2.5.1`。原 **2.5** 的 typed StartCommit terminal、kernel health/dependency readiness、PM 观察、合法 Wait/Close、Active 局部 D90及其后 slot reuse→Foundation 整代收口仍 Pending；ABI硬切、实际双 kernel/完整9/4 producer、资源freeze与guest也没有由本片交付。

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-foundation-classification.tar.xz)：22320120B / SHA-256 `d2a4344dff7453ca0ec2a6354f8a9da04928786152aade1eb122f1427bc37992`；350普通成员 /349 payload /133236008B，全部 member bytes 与 manifest 严格回读相等。
