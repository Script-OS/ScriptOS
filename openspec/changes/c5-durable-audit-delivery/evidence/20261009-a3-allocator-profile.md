# A3 2.3h：当前 allocator profile 文档

本项只统一既有32KiB profile的文档算术和历史取代链。当前 `mem::PAGE=32768`、`MAX_PAGES=64`；每个AllocationPage含8个4KiB VS页，每个2MiB extent含64个AllocationPage。memory-service的empty purge/extent图和MEM-HEAP-1 H2/H4据此更正。

D122保留2026-08-25历史64KiB决议，以2026-10-09补充显式连接实际提交 `58421b942df05508dbcc9a06553dca54981bf930` 及[B1既有有限验收](../../c5-normal-workspace-runtime/evidence/20261008-b1-allocation-page-profile.md)。架构/decision索引同步连接。MM仍4KiB、Reserve alignment_log2仍16；profile值、ABI和Rust实现没有修改。历史测量保留原profile和原验收边界。

Luna独立reader实际完成13项检查，报告10269字节/SHA `c487ff188e8dad5a6ea0029a312dd1da0d6e58cce6f4c7f8c0e97d3473f285f6`；Root逐输入全字节读回及实际git show原profile/D122提交通过，收据6575字节/SHA `4be187dfc116ef9b6eead4fd7b6cf0774c0625d0ecbea6c6ceae0def5e586712`。当前634项源码与实际producer23完全相同，没有为文档项重复运行Rust、构建或guest。

[固定清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-allocator-profile-manifest.json)保存原补丁、独立报告/reader和Root收据全文及最终文档事实。architecture/index的工作树另有其他agent的内核阅读段，本项只暂存profile一行；清单分别标明工作树与暂存blob，工作树报告不能代签foreign段进入提交。有限文档范围已由review agent初核，无新阻塞；最终读回作为包外补充记录。

本项不新增实际Installed/物理回收、普通应用容量、Native恢复、d9或完整M1验收，也不追认历史64KiB结果为32KiB结果。

## 固定读回补充

上文与清单中的note保留1717字节版本（SHA `a3a5e148c5d36177cb025c803079d12688632e232c0b6ad11600af223a9d2f59`）。清单45668字节/SHA `3a9757b78aab5a8f6d1df2e9ce31e90d23af1fa440bdaf04f87cca1ab95dbc22`，未在本段之后改写。

reviewer v80实际RC0，772固定输入两次全字节读回及readonly Git对象两次稳定。本项五doc、当前/历史链、13项独立检查与最终8个文档事实均通过；architecture/index暂存blob只含本项profile行。报告386619字节/SHA `16d2c71bdc7784aaf0bbca2966e90030981c82f228a19f564cda86b9c783230f`，reader24112字节/SHA `dd45489d5e9ea970bd8959b8e4d6f30d9918e614c3d326a729de85f228f29ab5`；Root完整物理读回243437字节/SHA `61aa19dc97a291b21722e6b8673f8cbbc30930f9be6debc6f69456a5e965204d`。同报告含首次启动/严格重启的独立事实，其运行范围另交付，不作为本文档项的新验收。
