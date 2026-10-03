# MM 四态与栈增长审计证据

报告见 [逐项审计](../../20261003-mm-core.md)，代码基线 `97f75de53c3f031a45dcbeb44e1a8cbebe27ac0a`。本轮只审计/立项，不修主线实现或改变C5门。

五条命令RC0：一次离线生成harness lock、14项原源码模块tests、一条debug诊断、一条release诊断及1项kernel exact host test。**15个唯一原tests通过，4个当前panic观察另计**；诊断程序的RC0表示断言观察到当前错误，不表示修复成功。

- `runs/`逐字节保存22个原文件；五份stderr无损gzip，mtime=0，原metadata路径不改。`original-copy-map.json`核原字节、保存字节与gzip解压SHA。原files.txt列的是创建它之前的21文件，run-summary的evidence_files是其生成时子集，最终清单以manifest为准。
- `harness/`保存Cargo.toml、生成Cargo.lock及lib/main。`#[path]`直接编译当前mm_core源码，未修改或复制主线机制；路径绑定本地checkout，不能把该manifest称为任意位置直接重放入口。MAX整页数只用于数字模型，未申请对应物理backing；`allocated_backing_bytes=0`是harness说明，由源码消费范围核对，不是物理测量。
- `actual-tests.json`由root独立核五份metadata/原stdout，保存15个实际名字及baseline物理fn声明。未执行filtered tests。diagnostic原stderr分别保留mm_core.rs:137/143 panic，debug/release各两个；不是测试失败，也不是生产故障或用户可达性证据。
- `baseline-inputs.json`引用Git不可变的code/build和选定task/spec输入；`source-slices.json`及`slices/`保存原字节与行范围。MM core顶部明确尚未接production trap/IPC；kernel闭环使用测试gateway/local binding，不证明实际trap/HS/hart fence。
- `cleanup.json`记录唯一owned target初始不存在、root实际807764KiB与精确删除；原14目录、managed C4 fixture与独立旧raw存在性保留。`prepare-evidence.py`是一次性保全/清理记录，会写文件和删除该owned目录，不能当只读复核脚本重跑。
- 并行M1文档与backlog保留且排除于本提交；两个共享索引仅提交本轮新增行/段落。`concurrent-work-preserved.json`、delivery记录与Git差异说明该边界。覆盖盘点是静态定位，不是其所列future tests已执行。

只读复核使用`verify-evidence.py`，不运行Cargo、生成工件、签名、修改文件或清缓存。完整MM-2/PAGER-2、普通admission与登录/shell/`/app`/`/deps`证据仍由原任务持有。
