# VFS/Environment审计证据

输入HEAD为`2413650191bdf65e447920196a98489bb3e428b7`。32个真实测试声明中实际执行27项，StartupData的5项只读未运行；三个Cargo命令RC0，fs显式单线程。不宣称guest、formal VFS/Environment、登录或普通应用通过。

- `baseline.json`：33个输入、24项不可变源码/Cargo及34个并行tracked修改SHA。
- `inventory.json`：真实声明、feature条件和限定目录/树的runtime inventory。
- `execution-summary.json`：原runner产出的三条argv、关键env override、UTC、RC及实际测试名。
- `raw-execution.zip`：14个原始日志/脚本/metadata成员，字节未改；摘要见`raw-execution-members.json`。完整继承进程环境只保留在本地target，未归档；不能把该未归档环境宣称为最小可复现环境。
- `observer.rs`、`observation.json`：真实未修改fs/fatfs rlib的10条单线程观察，含rlib SHA、rustc argv/版本及源码SHA；FAT卷只在内存中创建。两条build/observe均RC0，Ok输出是所确认错误现状。
- `source-slices.json`：26个物理编号源码段；Atlas cached行号不作为编辑坐标。
- `documentation-context.json`：9个当前设计原文及5个task段，显式记录untracked来源。保存证据不创建另一规范权威、不暂存foreign设计；原文链接按当前worktree检查，不承诺本commit单独具有完整M1文档。
- `cleanup.json`：128948KiB owned Cargo cache和1355240-byte observer binary已清理；其他target未删除。
- `pagination-observer.rs`、`pagination.json`和`pagination-execution.zip`：另外5项目录offset观察及30个原始成员。cargo build/link/observe均RC0，但仅构建没有新test；36776KiB owned缓存与1319704-byte binary已清理。原source/argv/env/UTC/RC保全，没有执行脚本快照。
- `verify.py`：核对成员SHA、Git基线源码、源码段、真实测试输出与观察一致性。执行不构建、不修改OS实现。

三个新change均PROPOSED，15项实现task全部未勾选；FAT path-reopen迁移归已有C5 E2。EnvPolicy不是EnvView authentication或EnvBlock codec；StartupData引用不证明payload/映射存在。原C5 apply与长期VERIFIED门保持独立。

`validation/results.json`保留补充分页发现前26项/两change的原验证；最终补充结果另存，不覆盖历史检查。
