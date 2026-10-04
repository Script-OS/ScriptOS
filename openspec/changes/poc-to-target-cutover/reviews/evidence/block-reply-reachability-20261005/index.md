# Block Reply reachability evidence

本包支撑[20项审计](../../20261005-block-reply-reachability.md)。源码与宿主测试绑定a1976e33；B20仍待证，未新增确认缺陷。

- `bundle.tar.gz`：552个基线文本输入及2个machine profile源、指定task/spec与旧报告、分时源码清单/漂移快照、重构/构建/8项宿主测试/两strict的原输出和helper。
- `manifest.json`：包及每个member的SHA256/大小；`scope.json`限定运行和非运行范围。
- 初始240文件、expanded 552文件及之后peer WIP漂移分开记录。宿主副本逐文件与同一Git提交核对，3处WIP只在副本内恢复；首次构建缺machine profile失败后补同提交2个.rs，第二次构建通过。没有对production修补。
- 8项唯一既有测试各执行一次，使用默认feature；Buffer mapping closure receipt是test constructor。无formal dispatcher执行、C4 feature矩阵、RV64/签名/QEMU或实际PTE/TLB/Write证明。
- `publication.json`只声明本报告及两份导航中的独立插入；不签收并行实现、不修改原任务勾选。首次runner字段错误在Cargo之前，另存setup记录。
- `cleanup.json`记录归档读回后删除的自有临时源码副本和Cargo缓存，共180,529,201逻辑字节；完整源与原日志仍在包内，归档hash清理前后相同。没有清理peer构建、C4/raw证据、最终ELF或签名key。

只读验证：`python3 verify.py`；附带当前报告及导航比对：`python3 verify.py --current`。默认验证无需Cargo、原临时目录或ELF。
