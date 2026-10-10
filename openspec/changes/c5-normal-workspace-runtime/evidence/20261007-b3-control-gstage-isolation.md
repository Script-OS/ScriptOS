# B3 原 control G-stage 隔离

固定生产 parent `35ba42153226c7e31b54c5132a05dc35e5181236`。沿原3.1追加有限3.1.10，关闭本地copy背板的第二阶段映射范围；完整Wired publication/queue/RPC继续开放。

## 原 owner 与布局

原2MiB control lease、reservation record及物理计账保持。原G-stage control mid不再直接发布完整extent的RW megapage，而发布原表backing内一张4KiB control L0。c4配置前37叶分别为20页RW、17页RX/RO，其余475叶为零，全部NX；G-stage所需U=1与SoS supervisor VS的U=0属于两个stage。HS仍以自己原physical backing写RX。非c4仅保留原前三页RW，其余509叶零。这里的零映射是原映射机制事实，不表示已经建立了queue、snapshot生产者或实际硬件运行隔离验收。

原move-only `BootWorkspaceGStageTables` 将已有source pointer改为contiguous private lower span：前32张表继续覆盖最大64MiB source，第33张专用于control。没有新增owner、persistent字段、FrameLease、allocator或quota；原G-stage plan最大声明页数175→176，仍位于同一个2MiB table extent。原builder逐页核完整33页物理连续性/有效性，原empty和table/backing separation共同核全span。原G-stage digest按实际planned pages逐页哈希，receipt继续绑定该digest，signed SoS VS table预算没有混入GS页数。

publication在root branch无效时写source/control/resident，root最后发布并fence。live与source-closed校验共同核control table pointer及全部512叶的exact HPA/权限/零尾；原runtime物理materialization和resident scrub继续调用该闭包。source-close只撤source leaves及mid指针，保留control表和resident；Drop先撤root并fence，再清全部private mid及33张lower表，然后沿原resident release。完整lease的Prepared release/Published quarantine保持。

## 实际门

| 最终固定输入/门 | 实际结果 |
|---|---|
| c4 原private aperture模块 | RC0，16 passed/0 failed |
| c4 原kernel模块 | RC0，11 passed/0 failed |
| 非c4 原private aperture模块 | RC0，16 passed/0 failed |
| 非c4 原kernel模块 | RC0，10 passed/0 failed |
| HS JSON RV64 formal-boot+c4 release库 | RC0，fresh=false/build-finished success |
| HS JSON RV64 formal-boot release库 | RC0，fresh=false/build-finished success |
| 原canonical HS none-elf ELF与128KiB栈门 | RC0，完整入口路径123984B/131072；原11合同控制通过 |
| RX只读→可写单因素control | RC101，0 passed/1 failed，flags215≠83 |
| publication映射全部512 control叶单因素control | RC101，0 passed/1 failed，首个范围外叶非零 |

host为53 executions/27 distinct Rust test names。新control testcase核全部512槽、dirty最后槽publication前拒绝、c4与非c4几何、live/closed权限及未映射尾漂移拒绝、source关闭只清前32张表、Drop全span清零；原source testcase继续覆盖1/511/512/513/16384页，含最大source与独立control并存。原ownership testcase补第33页才与root重叠的拒绝门。kernel新test核derive页数与原单extent上界，仅是planner机制；没有实际调用physical kernel materializer、完整签名M1 producer或运行guest。

两个counter各只替换HS同一生产源码中的一处：RX permissions helper的只读分支，或publication loop上限；其余667输入及整个Rust test模块与最终输入全等。前者publisher/validator同步产生错误权限，独立PTE断言仍拒绝；后者实际写出额外叶，在首个应为零的位置失败。这些是最终门的单因素控制，不称历史parent red或全部终态分支反例。

harness-v2使用exact source-final的private aperture、reservation、FrameLedger/frames、source及WorkspaceMemory；原boot_kernel只移除Native asm调用与hardware trap入口段，完整差异保留，plan/materializer/ownership/digest/receipt源码和Rust模块tests保留。platform从当前原源码仅作host cfg exposure。既有composite lib/boot_block/device/device_gstage为明确hardware adapters，不声称它们的普通device consumer测试或real CSR/MMIO。v1包含旧额外harness测试和旧platform，五个编译错误保留；v2去掉那些lib-owned旧测试并刷新platform，不是产品red。final-v2全部11个helper输入前后全等；counter helper仅保留owner运行后inventory，不伪造编译前观察，独立执行另行绑定前后输入。

## 保全与剩余范围

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b3-control-gstage-isolation.tar.xz)保留四组668输入、helper版本/变换、实际argv/env/RC/stdout/stderr、retained binaries及两组RV64 rlib/rmeta。`logs/final-source-build-checks.json`核当前两Rust与final全等、其余666 baseline输入不变、两个单因素完整tests相同及实际gate结果。canonical HS按原verify-formal-abi flags重建951240B完整ELF，SHA-256 `3259bac4c3a3774f26b435c6c3aea79bc4ff85fc0c0d6fb29cba2d7bb67ad130`；原stack metadata/assembly/callgraph门及11合同控制通过，仅证明这份固定HS代码的128KiB栈闭包。归档已逐项核验并清理本项专属target，有限3.1.10关闭。

真实protected current pair、stopped local transport phase、HS-only snapshot生产者、authenticated origin/sequence、原双方Invocation/Buffer Borrow/Reply/独立deadline/Audit/budget、queue/control reserve、cancel/ACK/unknown/death/D90、完整SYSTEM9/NORMAL4 producer、Native M1 admission、joint resource freeze和guest继续原3.1/M1；Native peer业务门保持关闭。

## 独立审查

reviewer 实际对 retained binaries 先作六次 exact list，再执行四项正控和两个同测试单因素反例：正控各 RC0/1 passed，反例各 RC101/0 passed/1 failed。实际 source/helper/binary 的执行前后绑定保留。原 observer 错把含 HPA 的完整 PTE 与权限位83比较，在六次实际执行完成后产生汇总错误；原 false JSON、五行已落盘执行、脚本和完整日志保持。focused recovery 只读现有记录恢复第六行，核其完整 PTE2147521619应为零；最终六项记录与152项 metadata checks全通过。未重跑测试，第六项没有落盘的耗时明确为null。

reviewer另读回53 executions/27 distinct Rust names、九组668输入map、四份RV64 rlib/rmeta和canonical ELF/stack gate，8项材料核对通过；这些数字分别属于实际执行和metadata核对，不合并成test数。冻结审查叶66文件/3324092 logical B，源码、原输出、observer errata和最终9444B报告保留；报告SHA-256 `a560f989806968864a4c0815165cc77f178a32f2f2e4ce1c86dd55c0ebe892f5`。树外两轮freeze清单SHA-256 `76b6788bd1d4261ecbca2721897a38da570bc782c96f3c936a63a415009e09d4`；Root实际核freeze两轮、原叶和副本的mode/bytes/SHA全等。既有translation-fence `nomem` compiler contract债务单独记录；本项固定Rust未纳入其修复，完整B3与guest继续开放。

最后树外QA首次用报告未采用的字面短语判断scope，产生一项metadata false；原9477B QA副本、最终10083B corrected QA及1326B focused erratum共同保留，固定66文件叶与manifest不变。最终QA的8项材料检查通过，SHA-256 `83fb3af0eca591e254fcf3331b0db036a8758460fd9cf793d51459976d53ff74`；erratum SHA-256 `72c6b7a98f86ba9b5c4f631e3dcc0792c54469dc4a73e54f0ec8ee8f0fb4255b`。Root自己的逐文件读回记录在archive的`logs/independent-review-copy-readback.json`，覆盖原叶、副本和外部freeze；reviewer随后提供的1499B树外root-readback是另一份相同事实的读回，没有追加到已冻结archive。

归档实际11784016B，SHA-256 `5c1354fe5dff6f3a4cdc99d49965e86420a4bdbef88b5f445ca6cda0de6f20f1`；2876项payload/2084项硬链接，manifest SHA-256 `a320cea59800770e5649ba62585f4245b42c1e68ae7371402caa2be61e54e8f2`。全部实际成员的mode/bytes/SHA及link target经stream回读核验后，才删除本项`/tmp/scriptos-b3-control-gstage-target-20261007`：933文件/539484454 logical B。归档与target无inode重叠，删除后payload未变；其它agent目录未清理。
