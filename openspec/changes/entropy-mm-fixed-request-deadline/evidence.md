# 2026-10-10 有限 deadline 修复

## 接受范围

旧基线 `31bc7d6c6ed522000247c4af62dcf6474a2c3911` 的 Entropy 源码为 76,938 bytes，SHA256 `010a9a246d3b91f4d3ea37e17994106bea65cdf2fe840544fff5a7fc1f9f30a9`。当前源码为 76,800 bytes，SHA256 `7dd41ea994c799124b4035edec9187e1911c12b7f6e5ce1fbd32a371c5ac194e`。完整差分只移动 `call_mm_until_terminal` 的 deadline 取得；没有修改其它函数、分类、常量或 cleanup。

reviewer v182 独立核对完整 prefix/suffix 和同一请求的 deadline 捕获，接受源码有限边界。其报告、三版 reader、两份失败 capture、原公开源码窗口和 seal 共 8 件已保留；receipt 31,543 bytes，SHA256 `c257eebaa63b720c3f62e0d7781175604a124b64c3a8781810321e873667cfe1`。

## 实际验证

| 层 | 本次实际结果 | 限制 |
| --- | --- | --- |
| Host retry 控制 | 原 Host5 库测试工件执行三项：第四次成功、四次耗尽且无末次 Yield、fatal 首次返回。3 passed / 0 failed / 0 ignored，RC0，0.081897209s。 | 原 dep-info 不包含 Entropy bin；不是当前 Native caller 的 Host 执行。 |
| Native linked build | 原 producer-v58 Entropy argv、feature、linker 和预算，实际 RC0，13.841907208s。新 ELF 117,624 bytes，SHA256 `728949e7bf34fb533d62949f2888f1db75ffac99f0c6c056c0176ca0a9ae852c`。 | linked build 不能代签运行成功。 |
| 原 Native gate | 完整原 Entry/ABI/ELF/call-depth 脚本仅替换输出和 ELF 路径。RC0，0.600645292s；`OK _start 12256`，原上限 65,264 bytes。 | 未执行 Guest、首次 seed 或严格重启。 |

Source646 完整快照在两层前后稳定，source-inputs 100,804 bytes，SHA256 `054a0d7e6773ddcce4133b4faac5fd4a91854ca21ccccd847637662d53b142a6`；与原 Host5 相比仅 Entropy bin 源码改变。它包括另项未提交 Assembly 实现，不能把完整快照解释为当前 change 提交的范围。

实际 gate receipt 3,734 bytes，SHA256 `4acb93e3c98a6a8fa2b1e04b2ce4151fc3289a3f2a8e10a928ee751168935be2`。

## 失败与磁盘清理

v1 的 Host Cargo 在 `shared/package-native-core` 写入时遇到 `No space left on device`，未产生或执行 libtest 工件；runner 随后的终态断言退出 RC1。这不是产品测试失败，也没有 Native 执行。原日志、Source646 和全部 437 个 compiler 文件（109,043,719 bytes）保留后清理专属 target。失败 retention receipt 307,857 bytes，SHA256 `038bc39601390a5b791339eae143236076c8621d2bd2ade551d19b15caf38778`。

fresh v2 使用已接受的库测试工件验证未改 retry 控制，仅构建当前实际 Native Entropy。完整 302 个 compiler 文件（146,143,182 bytes）经独立 inode clone、SHA256/size/mode 核验后保留，专属 target 已删除。receipt 316,320 bytes，SHA256 `b00c2eab5bcc99a384399671e228e5d301a2efea1d007aa0830e023662719280`。没有删除其它任务的 target 或证据 payload。

## 归档

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/entropy-mm-fixed-request-deadline/evidence/20261010-fixed-deadline-v1.tar.gz)包含 698 件完整源码、实际工件/日志、原 Native verifier、reviewer 材料、失败与成功 compiler copy maps；9,435,583 bytes，SHA256 `78d803362caf95867b89a2a033cfab36cdcb667f079709567782e3ef070f7513`。

[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/entropy-mm-fixed-request-deadline/evidence/20261010-fixed-deadline-v1-manifest.json)为 288,978 bytes，SHA256 `5a0b047e5c9b7b6e0ad841b1615999a077cd1d6f5cfef415d82457a2162f70a0`。逐成员 SHA/size/mode、gzip CRC/EOF 与源文件前后稳定检查均通过。完整成功/失败 compiler payload 留在 `/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1/entropy-mm-fixed-deadline-{adoption-v2,failure-retention-v1}/compiler-files`，由归档内完整 copy maps 绑定；没有在仓库重复存储这 255,186,901 bytes。

E-only `entropy-retry-contract-inventory-v1` 捕获的是修复后源码，但 deadline 摘要误沿用旧逻辑；该摘要不作为当前源码缺陷证明。正式依据使用上面的独立旧源码与 reviewer 完整差分，原候选保持不变。

严格 restart58 仍 FAIL，public diagnostic v7 在自己的 2048 条上限退出。两者不是本 change 的验收门，也不能据此勾选 C5 2.1h、无熵内存任务或 M1。
