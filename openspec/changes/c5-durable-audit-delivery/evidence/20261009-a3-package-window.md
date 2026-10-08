# A3 2.3d.1：Package 已认证 64 KiB 读取窗口

本片完成已有 Raw 请求/scratch 界与 Package owner window 的对齐。跨层总工作、高低水位及维护/终止预留、持续压力和完整 M1 仍开放。

## 改动边界

唯一 shared `PACKAGE_RAW_READ_PAGE_COUNT` 为16，字节界由既有4 KiB物理页推导，并在编译时等于原 Raw 64 KiB传输上限。Package linker 的命名零文件字节 RW/NX段、RootELF/retained artifact exact检查、machine bulk profile、MM import及runtime Acquire回复采用同一几何。Ready原规范preimage自动绑定该页数；独立完整preimage测试保持，named aggregate golden随真实几何更新。没有增加wire字段、跨请求缓存或持久信任。

catalog/record/mapping fill按64 KiB窗口分块，物理页/Index仍4 KiB。首次未知长度record probe仍由原reply总长裁剪，完整record上限仍156000字节。每次Raw Range继续验证整个backing ObjectID；Package继续验证完整mapping、全部Native/current trust和provenance、尾Ref及绝对deadline，成功后runtime才发布。失败私有staging不作为成功输出。

## 实际有限验收

- host-v25四组原Cargo测试：services308/0/0、shared614/0/0、kernel1250/0/4、packaging419/0/26。合计2591 passed、0 failed、30 ignored，66 suites、64个实际执行ARM64 Mach-O executable，共248447960字节。逐实际Cargo artifact/Running/retained、原命令/features/env、633冻结源before/after/current及producer-v12一致；相对host-v21只变11个本片源文件。
- 实际脚本覆盖catalog/record跨64 KiB、256 KiB fragment恰好四次Range、multi-fragment及17字节scratch尾canary。旧4 KiB/过大Acquire与RootELF窗口拒绝；完整Raw哈希、错误total/短读、未请求Native/provenance后缀、坏签名/倒序、尾Ref漂移及query预算/绝对deadline原拒绝全部保留并通过。256 KiB payload的无重试算术由64次Raw×64页降为4次Raw×64页；这不等于完整query或nested Block总预算。
- 原producer-v12实际20调用全部RC0，17原Cargo输出、7个唯一直接compiler include冻结。新 `prepared/system-kernel.rs` 的实际Package `ROOT_7_BULK` 为owner mapping3、page_count16；原root resident1024/workspace2560页ceiling及原minimum startup gate保持并实际执行。实际assembled source.bin的Package root index7/role8计划为virtual201/preserve127/resident199页；加原512页heap必要startup投影713/639/711，各轴低于root1024。对比v11完整计划三轴均增加15页。只读投影由Root复跑/逐字节核验；不签workspace总和、runtime峰值或压力余量。
- 新Package原VU/call-depth门RC0：`_start`126976/131072字节。新SYSTEM kernel原call-depth门51个runtime roots全部通过，bootstrap64272/65536，generation exit236720/507904；HS原栈门 `_start`123552/131072。原函数、递归guard、AWK及预算保持；这些单独门不冒充完整formal ABI。
- native-v12已实际清理1597748422字节，17 retained输出和protected firmware前后哈希不变，cleanup后磁盘可用82445053952字节。没有清理他人目录。

## 保留失败与证据闭包

host-v22五处Fake owner数组尺寸编译错误（RC101、无执行binary）；修正included durable/provision fixture后，v23真实307/1/0，旧NotFound probe脚本长度失配。修正后v24 services308/0/0，shared旧named Ready aggregate golden一项失败，独立Package完整preimage测试通过；更新几何golden后原四组v25全部通过。失败日志/收据/实际binary/原633源身份均保留，v22/v23/v24源由最终完整633树加4/2/1个实际历史delta精确重建，不将失败改记成功。

实施线程完整读并核验外部Luna草案后采用测试，补齐上述遗漏；保留错误function归属的projection v1及其只读更正v2，未采用把独立literal16断言改成自引用的草案。host curation草案的native pending是生成时历史状态，由实际producer-v12收据明确替代。实施封存核验v1误将payload的禁止symlink规则用于LLVM工具输入而RC1，v2按已记录canonical目标核验成功；不是产品或原栈门失败。

同目录manifest与连续part包含实际host/完整最终源及历史delta、producer/原栈门、cleanup、核验脚本、有限验收文档和草案身份。逐成员type/mode/长度/SHA及分片连续stream由实施线程实际重验；独立review结论另记。实际签名私钥只由原producer按外部路径使用；私有字节与compiler/tool/rlib blobs不复制入证据。

本片没有新guest，不签DescribeCapacity claim扫描总预算、Raw→Block整体成本、高低水位恢复、满盘、普通暂停/维护或终止预留、两侧净额度、A3整体或M1。
