# B1 初始 root 内存预检

本片补齐原 B1 2.3 的一个静态拒绝门：已批准的 M1 source 输出前，检查真实 RootImagePlan 的初始 Wired 用量是否满足同一画像的 root/workspace 内存上限。原 kernel C4 消费同一投影。没有增加预算或完成整代资源 freeze，2.2/2.3/2.5 保持开放。

## 同一算术与批准来源

`RootImagePlanView::memory_page_usage()` 返回既有 `MemoryPageLimits`，单位仍为 4KiB 页。解析器已要求 Wired、页对齐及合法 mapping；投影逐项 checked-add：

- virtual：所有 mapped 页，加两端 guard 页。
- preserve：PrivateImage、ZeroedPrivate、Stack；SealedImage 不计。
- resident：所有 mapped 页，guard 不计。

kernel 原 `derive_boot_generation_blueprint` 保留 immutable/private/zeroed 分类统计供物理 blueprint 使用，C4 的三维校验改用同一投影；每根比原 semantic limits，再累加实际用量比原 workspace limits。原 overflow/error 边界与 C3 路径保持。

`encode_approved_m1_boot_source` 的本地 bundle 校验只取已批准 `BootServiceSet` 的 runtime memory。原四个对象摘要核对后解析 plan，检查每根及工作区三维上限，超限返回既有 `ApprovalMismatch`；checked aggregate overflow 为 `SizeOverflow`。两个 bundle 和 provenance 完成校验前不调用最终 serializer。没有修改低层无批准参数的 source codec、wire/digest 域或 `MachineMemoryReserves`。

子根 ceiling 可以重叠；这里累加实际 plan 用量，不合计 ceiling，不预留、不扣 reserve，也不产生运行账本或批准缓存。动态 heap、kernel/页表、HiveBase/handoff 和运行 reservation/commit 仍须各自原 owner 验收。

## 固定实际九 plan

输入固定为 `e50a43a8d4ce8ed4d88aedc379c2bfdecc708fe1` 的 [SYSTEM 九根制品归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-system-nine-artifacts.tar.xz)，SHA256 `80e0d04b9dcbb0706b42d7c94854751069892bd7f0ba0fc2738c4a60fcf4a7b5`。只取九份已生产的 plan；本片没有新 RV64 ELF 或 guest 执行。独立 Python 按固定 LE record 计算期望值，standalone Rust proof 用最终共享 API 回读并比对。

| root | virtual 页 | preserve 页 | resident 页 | 原每根 1024/512/256 fixture |
| --- | ---: | ---: | ---: | --- |
| PM | 26 | 16 | 24 | 满足 |
| MM | 189 | 153 | 187 | 满足 |
| Audit | 354 | 344 | 352 | resident 超限 |
| Block | 35 | 19 | 33 | 满足 |
| RNG | 33 | 19 | 31 | 满足 |
| RawStore | 952 | 850 | 950 | preserve/resident 超限 |
| Entropy | 42 | 19 | 40 | 满足 |
| Package | 179 | 111 | 177 | 满足 |
| Assembler | 98 | 75 | 96 | 满足 |
| 合计 | 1908 | 1606 | 1890 | 不是整代资源预算 |

九 plan 包含全部四种 mapping kind。DMA、RawStore staging、stack 已在 mapped 用量中，不能再加一次。Package 持续 2MiB heap 和 Assembler Ready 前 192KiB 临时 heap 不包含在本表。本表说明旧形状 fixture 不能批准真实启动；不能把增加 fixture 数值代替唯一 provisioning 和物理容量核定。

## 验证

全部仓库 Cargo 使用 pinned stable 1.98.1，`--locked --offline`、jobs2、incremental0、本片独立 host target。standalone proof 先 offline 生成自身 lock，再 locked 运行；仓库 Cargo.lock 未改。

- packaging lib：167 passed、0 failed、16 ignored。新增用例对 SYSTEM9/NORMAL4 每根每一维少一页、workspace 每一维少一页均拒绝；精确实际用量及合法 overlapping child ceilings 接受。
- shared 默认：240 passed；`boot-handoff,raw-store-format`：356 passed；均 0 failed/ignored。原 root plan 测试检查 9 virtual / 4 preserve / 7 resident，包括 stack guard。
- kernel 默认：1048 passed；C4 最终源码：1144 passed；均 0 failed/ignored。原 C4 root/workspace 初始需求拒绝测试继续通过。
- actual proof 编译运行 RC0，九份 plan 投影与独立算术相等，并检查 Audit/RawStore 在原 fixture 下不满足上限。它不构造最终批准双 bundle；approved encoder 拒绝门由上面的双侧 fixture 测试覆盖。
- scoped rustfmt、两个 OpenSpec strict、diff 检查 RC0；Luna 对三产品文件只读复核没有阻塞问题。

归档保留九条 Cargo 控制/日志，均 RC0。初始 packaging 的18个 source tests 和首次 kernel C4 的1144 tests 先于新增测试，最终五个完整配置编译最终源码；没有把先行结果当最终文本的证据。Luna patch 格式不适用于 `patch`，dry-run 在编辑前拒绝；仅转换 test hunk 后使用 apply_patch，未产生 Cargo 失败。首次输入 capture 因 standalone proof 的相对 `src/main.rs` 无法解引用而拒绝；随后按其明确 manifest/cwd 核对并捕获，missing 为空。该 capture 的原脚本、错误节选和说明保留。

没有运行完整 formal/QEMU、动态内存容量或 seed failure。NORMAL 四根实际 producer、唯一双 VM provisioning、两 kernel/source/handoff、ordinary authority/transport 与物理资源 freeze 仍待闭合。

## 证据与磁盘

[本片归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-initial-root-memory-preflight.tar.xz)：2181384B，SHA256 `e6a32ce4a8ee4e061293153337bd10bcc99f1ef89ac12d5ae0f8ec73df52757a`；385 ordinary file members / 384 indexed payloads，20206034 payload bytes。member-index 排除自身、外部本说明及 tar。

保留三份原/最终源码、三 progress、223 repository inputs（15204485B）、76 depfiles、368 external hash-only、4 generated inputs、nested-test watcher 快照、九 plan 及其原归档成员摘要、实际算术/proof、执行控制和只读 review。external 只有摘要，不宣称环境 hermetic。

先归档全部成员回读，再仅清理本片一个 host Cargo target：826 file/inodes，712873860 logical / 751656960 allocated bytes（约717MiB），磁盘可用74GiB。清理收据加入后重新打包；删除前与最终 archive 摘要分开记录。review 目录与 foreign 插件文件未改。
