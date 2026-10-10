# A3 2.3f：Native 静态栈门绑定实际批准映射与 SP

本项完成正式 M1 producer 的有限静态资源接线。`build-m1-machine.py` 在原 20 调用后、写 `completed.json` 前强制执行统一 Native 栈门，失败即停止交付。复用同次 Cargo 的 shared/packaging 库、实际编入 HS 的完整 machine manifest、canonical source/bundle/plan reader 和原 Native VU/call-depth 函数。未增加运行时实体或提高栈预算。

## 身份与可用栈

每根核对 workspace、role、ABI、批准 plan/image digest，并对实际 payload 重算 digest；Bundle 的结构解析不代替 payload 校验。实际 StartupData 的 EntryContract 必须等于批准合同，完整实际 ELF 加同一 EntryContract/Ready 按既有公开 PackageRevision 公式重算，结果同时等于批准 root 和实际 plan。故同 revision 的另一 mapping/SP、另一 image 或 ELF 不能替换本次工件。

实际 canonical Stack mapping 的 `initial_sp_top_offset` 是启动 SP 的上界，原 materializer 的批准随机 padding 最大为 256。逐根使用 `min(131072, initial_sp_top_offset - max_stack_random_padding)`，只收紧原证明上限。实际最低可用 64/128 KiB 栈分别为 65264/130800 字节；Raw/Assembler 更大映射仍受原 131072 上限约束。原未知调用、递归、类型及排序证明门保持。

## 实际执行

producer-v17 原 20 调用全部 RC0，17 产物、7 direct compiler includes 与输入 before/after 稳定；外层实际 177.774 秒。mandatory proof 共 15 次调用（编译 helper、canonical 投影、13 原 Native 门），188 个固定输入、139 个输出事实全部稳定。

| Workspace / root | 原静态峰值 | 收紧限额 |
|---|---:|---:|
| SYSTEM PM | 11504 | 65264 |
| SYSTEM MM | 20784 | 130800 |
| SYSTEM Audit | 21840 | 65264 |
| SYSTEM Block | 12208 | 65264 |
| SYSTEM Rng | 12416 | 65264 |
| SYSTEM Raw | 65472 | 131072 |
| SYSTEM Entropy | 12272 | 65264 |
| SYSTEM Package | 126976 | 130800 |
| SYSTEM Assembler | 29744 | 131072 |
| NORMAL PM | 11504 | 65264 |
| NORMAL MM | 20784 | 130800 |
| NORMAL Audit | 11408 | 65264 |
| NORMAL Assembler | 29760 | 131072 |

Package 静态余量 3824 字节。15 个 Native/kernel ELF 与已接受 producer16 完整字节相同；host CLI 和 HS ELF 不同。对新 HS 工件实际执行原 HS-v19 门，RC0、123552/131072；保持 llvm-readelf 原 alias argv，绑定 resolved 工具字节、mode 和 alias resolution before/after。

真实 Audit fixture 上六项 Rust 回归实际 6 passed / 0 failed：同 revision 缩短 mapping、降低 SP、canonical StartupData 不变的 image payload 替换、完整 ELF 字节替换、Entry/Ready 替换，以及 padding 耗尽/原上限不放宽。随后对正式交付 helper 执行五种仍可通过外层 canonical 解析的 source 替换和一字节 ELF 替换，六例实际 RC101；正例 RC0。仅将同一原 Audit 图的 LIMIT 从 65264 改为 3824，原 AWK 实际 RC1、`FAIL _start 21840`。没有修改产品输入掩盖负例。

独立 reviewer sealed report 543539 字节，SHA256 `9d18b59c80c4fbae9dab2a3224890debee613a4ed6c84169e10cc08516398fc3`，1308 固定输入三阶段核对，通过本项有限门。Root adoption-v2 实际 RC0，receipt SHA256 `6d6ebabfc3a1cf43abda146816a08083f05774056fd793a04521d2eb4c1456fa`，重新核完整当前输入、调用、13 根、六项回归、七负例和新 HS。v1 readback 错将会被后续 NORMAL build 覆盖的 Cargo mutable 路径当作当时 Audit 产物；v2 按对应 retained ELF 核对原 receipt，原 v1 包装器失败保留，未重跑产品替换历史。

## 源码、归档与磁盘

当前 compiler inventory 为 634：相对 d5 的 633，仅 producer Python 变化并新增 Rust helper，其余 632 源不变；新 Python verifier 独立绑定。沿已提交 d5 manifest SHA256 `b59db323675aad0d0575068f3e2a7d40915af8bb29559a11e5ee6c11788a04df` 引用不变源，不重复保存四 crate host 工件，不声称新 634 源已经执行历史 2605 测试。

归档保留正式 producer/proof、实际回归及负例、HS19、Root adoption、独立 review 和探索草稿历史。清理前复制本次实际 68 个 host dependency 库共 102154173 字节，逐字核对；随后仅删除 Root-owned native17 Cargo target **1598063718 字节 / 2713 文件**，全部输出、retained 库和固件保持稳定。host/reviewer/foreign targets 保持原所有权。

本项只验收静态映射/SP 与原峰值接线。原 boundary 名称豁免另列 2.3g OPEN；全局预约、水位、动态压力、同盘重启 F1、普通 Start/login/shell/app/deps 和 M1 继续各自验收。

## 封存结果

实际 archive-v1 RC0，688 tar members / 687 payload，gzip 82532719 字节，两个不超过 40 MiB 的分片。重拼 SHA、所有 regular member 大小/mode/SHA、输入 after 稳定和 gzip EOF/CRC 通过；临时完整 tar 已删除。见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-native-stack-plan-manifest.json)，SHA256 `1894aea63eb37518bef631e4d70e32b2f89411a5f97ce50c3dc5392dec48332b`。归档 note 为此段追加前快照；Luna note 按 UNRUN 草稿保留。OpenSpec strict 两次实际 RC0。
