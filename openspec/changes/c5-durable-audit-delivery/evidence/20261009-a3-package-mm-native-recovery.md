# A3 2.3d.7：Package MM owner-window Start 恢复

复用既有AcquireBulkBufferWindow四次attempt：仅未创建Invocation、零payload的canonical Start WouldBlock在前三次后Yield，沿同request/profile和一次计算的绝对deadline继续。provider Pending消耗同一四次界；第四次拒绝原样返回，不增第五次或尾Yield。已成功Start后的Wait/Take/close、terminal Transport/Delivery、Clock/Yield和其它Start错误不重发业务操作。

## Host与原工件门

三组新增边界测试覆盖连续和混合WouldBlock/Pending、第四次成功与耗尽、固定request/deadline、无额外调用及尾Yield；成功Start后的Wait/Take/close、terminal Delivery/伪transport、非canonical回复、Clock/Yield等失败按原路径清理停止。最终格式化后host38完整affected services suite实际325 passed/0 failed/0 ignored；独立host/source准入通过，634源逐项匹配producer19。

producer19仍是原20调用/17产物、mandatory Native13根/kernel51/bootstrap/restore-prefix/HS门。Package实际126976/130800字节；HS123552/131072、bootstrap64272/65536、kernel最大236720/507904、restore-prefix0。当前完整源码、实际ELF/dep-info/include、资源门、工具及严格first19/second19复用已提交[F1确切归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261009-f1-system9-restart-manifest.json)。两严格运行各21事件/九Ready及额外restore/finish，结果各PASS；该验收不替代下面的有限恢复观察。

## 实际有限 Native 恢复

v4使用同first19退出盘副本，mandatory receipt pin与父12文件、source634、producer/工具/ELF全部before/after稳定，QEMU/GDB cleanup各RC0。Package原公开frame1524944488、gp3083556864；首次MM request1/profile1/endpoint slot4、deadline101742187950/epoch2在实际capsule耗尽指令返回`[10,0,0,0]`，原frame PC+4。一次Yield成功，期间一个Audit原公共request/copyout后commit/同frame656字节Success样本；本观察不统计全部Drain数。

第二次Start沿同8个公开words返回Invocation844424946909189，仍是原Package frame/PC+4。随后同Invocation Take取得56字节，原user返回PC/gp/live16指令逐字匹配当前Package ELF，实际user bytes与kernel reply一致；同Invocation Close为零payloadSuccess/PC+4。

官方当前host38 MM decoder实际RC0：Buffer `0x0006000001000006`、GVA `0xb7d4b000`、length65536。GVA恰为实际image base（gp减0x800）加原ELF `__scriptos_package_read_buffer_start` 0x96000；end0xa6000，原owner页范围不扩大。Root完整stopped readback实际RC0，adoption9024字节，SHA256 `6bb1f18581ddc64a8d92c165a6a543c6a366924b72c4965cd506324ac92fbe65`。独立855固定输入三遍稳定，report331806字节，SHA256 `896781ad15a418f555ea8d8fbfee37a39b908cde63f3a18ffa4c126d54ff53b1`；Root完整读取通过。

## 保留失败与边界

v3在第二次Start准入后关闭MM相关观察点，因此不含后续owner回复；原公开failure snapshot存在于GDB MI的token26，首版Luna只读摘要遗漏它，两个版本保留。v4补齐Take和Close，但Wait过滤误用saved a0与Invocation比较；公开WaitControl的target在a3（saved regs[13]）。该运行未观测Wait配对，不能把缺少事件认定为产品没有Wait；原源码与host失败清理测试按各自证据验收。

v3/v4随后原observer均进入ReadyFailed，状态14。真实32字节failure digest按生产Package域和整数序列精确匹配Heap stage9、ResourceExhausted、exhaustion5、step3、phase6：64poll落在Take正常末尾。这不是对连续Take阻塞、provider Pending或新MM故障的证明。原失败终态及直接decoder输入/RC保留；decoder-v2缺少format参数的真实编译失败亦保留，Root更正为v3后实际编译RC0、91输入before/after稳定。既有package-query-memory-lifecycle按Heap真实状态迁移继续处理。

仅关闭d7有限owner-window恢复；补充诊断不是strict PASS，未在其内观察Package Ready。shared/Audit Start、全局MM预约、A3压力、完整query与M1保持各自开放。Root/Luna静态caller anchor只用于将公共gp/PC定位到当前ELF，标为UNRUN，不能冒充Native观察。

## 封存结果

Root archive-v1实际RC0：94个regular成员、压缩11251533字节，单片小于40MiB；[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-package-mm-native-recovery-manifest.json) SHA256 `999dd615dfcf5746ee333d301ebcb639734a6e02cc2d19c5285e3674954f0093`。重拼SHA、全部member大小/mode/SHA、gzip EOF/CRC及原输入after稳定均通过，临时完整tar删除。依赖F1 `d112dfff`与d6 `5dc2ddb9`的确切manifest/parts复用，producer/source/libs/FW不重复。归档内本说明保留封存前版本，此结果为后附记录。

封存后独立审查更正一个说明字段：原归档文案和Root adoption-v1把WaitControl target误写为a1；实际shared/runtime wire的words[0]是control、words[1]/[2]是deadline、words[3]是target，即a3/saved regs[13]。当前文案已更正；原归档字节保留。v4过滤a0的机械缺口及未观测Wait配对结论、真实Take/Close证据均不变。

独立归档门实际RC0：107固定输入三读稳定，94个regular/93个payload全部size/mode/SHA通过；压缩11251533字节、解压tar207687680字节及gzip EOF/CRC一致，F1和d6确切依赖复用通过。report55534字节，SHA256 `7f064b86e6cd8dc1416917d2441bff2a460f3e048c4559937efa7812408b8d4d`；reader16318字节，SHA256 `edf54e89d6d5cd76b9233070c8791e07bc76325e1d61135b8c4cdcc6bee4d9d6`。Root已完整读取两者并确认字节与metadata稳定；本记录后附，不重写封存字节。Wait字段更正不增加原生Wait观察，d8/d9及Heap后续仍开放。
