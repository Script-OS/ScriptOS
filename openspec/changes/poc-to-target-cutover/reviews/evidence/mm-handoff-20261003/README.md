# MM handoff 审计证据

基线`1d2d4685bdfa3e247ba9655633e3e24a280a23a6`，报告见 [逐项审计](../../20261003-mm-handoff.md)。所有测试为既有host tests；没有新测试、主线Rust/authority修改、raw/ELF、签名链、cross/QEMU或硬件执行。

20命令均RC0，27次成功执行、25项唯一通过、0failed/ignored。kernel features为`formal-c3,c4-memory-import`，shared/服务为`c4-memory-import`；均locked/offline/lib、单线程和64MiB host test stack。`actual-tests.json`由root按每个原stdout和baseline实际fn声明复核，不以代理summary或zero filter推定成功。

- `runs/`：逐字节保全所有原metadata、stdout、runner、初始17项summary和追加摘要。stderr以mtime=0 gzip无损保存；metadata内原`.stderr`路径保持不动，经`original-copy-map.json`找到保存文件，解压SHA须与原一致。原`files.txt`是生成时清单，不是压缩后目录清单。
- `baseline-inputs.json`：可由immutable Git baseline恢复的Rust/manifest/lock与选择的task/spec inputs；不复制整仓源码。`source-slices.json`及`slices/`保存关键条款和源码行切片，逐字节对照Git，保留原空行。
- 两份`mm-handoff-*.md`：只读库存与测试预检原稿，声明不是执行证据；预检漏列的两个shared tests以原stdout和最终root统计为准。C3容量只静态核，C4容量exact test动态通过。
- `root-state.json`、`cleanup.json`和清理raw输出：root核源码/build inputs仍等于基线、专属target初始absent及root所见967300KiB精确删除；代理先前967564KiB观测保留。14原目录、managed C4 fixture与旧raw存在性前后全等，未删除其它target。
- `prepare-evidence.py`及`resume-cleanup.py`是本轮复制/保全/清理记录，不是只读verifier；首次把先前du固定相等而在删除前断言失败的RC1工具输出保存在`preparation/`，恢复脚本以当前du为观测并核唯一ownership后完成删除。这不是Cargo/test失败。不要再次运行这些脚本当审计复核。只读复核使用`verify-evidence.py`，不会Cargo/签名/修改文件或删除缓存。
- `delivery-checks.json`保存四项严格 OpenSpec、范围和链接检查。交付汇总初稿的语义判定及命令数组覆盖被纠正；首次只读 verifier 在完成20条原始命令核验后，因汇总的 parsed RC 数组仍只有14项而退出RC1，输出与当时manifest保存在`delivery/verifier-first/`。root按全部原metadata/原stdout SHA补全至20项；该失败属于交付汇总一致性，不是测试失败。两次覆盖纠正前的交付文件逐字节保留；更早未保留原字节的草稿只记录观察，不补造副本。

原两页fixture的translation counter只证明host机制；scrub Retry发生在首scrub调用，未覆盖首成功回收后后页Uncertain。MM Candidate和formal/HS路径的源代码定位不代表本轮执行。C4正常出口保持原证据owner；两项新PROPOSED和已有P1补充没有打开C5 apply、登录/shell或普通`/app`/`/deps`。
