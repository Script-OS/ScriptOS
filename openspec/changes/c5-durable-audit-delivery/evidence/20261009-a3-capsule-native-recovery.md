# A3 2.3d.6：未交付 capsule 的有限背压恢复

64个未交付capsule与2048个创建序窗口有不同释放条件。仅在累计窗口检查通过、capsule均占用时，将原零效果拒绝改为WouldBlock(10)；此时尚无Invocation、charge、wait source、EventId、队列或附件效果。累计满窗、失效准入及其AuditUnavailable/fact/失败路由保持，Drain不退款创建序窗口。Native ABI13 §5记录该合同。

## Host与实际工件

host36实际kernel1251 passed/0 failed/4 ignored、services322/0/0，覆盖拒绝前后全部关键状态、真实Drain后下一次准入、满窗优先和Drain不退款，以及原IPC/失败/Raw Read/Write/Flush/custody矩阵。独立host36报告376446字节，SHA256 `a55b25fcd204a04247ae4499e8ac0fa8340afccd9a4ec48f2e7c9846290e479b`；Root完整读取通过。

当前producer19的kernel与producer18相同，`create_with_audit_failure`位于0x163c74、3830字节；相对producer16该函数仅capsule耗尽指令0x164408的立即数20变为10，64槽扫描与累计窗口未改。原Native13根/kernel51/bootstrap/restore-prefix/HS门通过；HS123552/131072、bootstrap64272/65536、kernel最大236720/507904、restore-prefix0。共用producer/source634/host38/资源和严格两轮证据复用[F1确切归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261009-f1-system9-restart-manifest.json)，不重复producer、源码、68个host库或固件payload。host36源与该634源仅两个Package文件不同，kernel源逐项一致。

## 实际 Native Raw 恢复

诊断使用已通过原严格first19的停止盘副本，mandatory父receipt pin及完整父12文件不变；同producer19、原工具/ELF、完整634源before/after不变。观察器仅读取公共Native frame、官方Raw控制80字节与返回48字节，实际指令逐字匹配当前ELF，没有修改guest指令或状态。

原Raw role6 frame1524943848的BlockRead为LBA13824/count8、deadline101540628750/epoch2。首次Start在实际capsule耗尽分支返回`[10,0,0,0]`，同frame PC只前进4；旧snapshot Close成功，Yield成功。随后64个Audit Drain逐一具有原公共request、copyout后commit及同frame/PC+4的656字节Success回复，另三个零效果WouldBlock Drain不计成功。

第二次snapshot使用新的handle generation，完整80字节descriptor、请求和绝对deadline与首次相同；第二次Start返回Invocation844426003873801。snapshot Close、同Invocation terminal Wait、Take48及最后Invocation Close全部成功。Wait结果为`[0,0,1,4294967296]`，实际48字节wire经当前host38官方shared/runtime decoder解出canonical BlockRead及BlockServiceReply Success，实际decoder RC0。

Root完整readback实际RC0，adoption9580字节，SHA256 `3fc485d46ef9c8d05990c628a7ea1bc93dcf1e7358b4ebffed844f0f4a7f2a21`。独立851固定输入三遍稳定，report335112字节，SHA256 `7776f8e83c4b5128cb062375372ed8c2ae1557490e93e3ed5c89f7fc0ec7c12e`；只接受原0–223 Raw前缀，不代签MM、后续全部诊断或连续压力。

## 保留失败与范围

诊断v1的机械错误将GDB有符号satp右移结果误当无Sv39；另保留原失败及Root更正，不推断CPU地址空间或产品失效。v2在已完成Raw前缀后记录到1024事件上限，Root实际SIGINT停止；原receipt写budget而漏记停止，原件与独立Root stop同时保留。Root首版Raw readback对嵌套观察元数据的比较失败，第二版核公共字段并分别绑定嵌套事实后通过；两个版本日志原样保留。

只关闭2.3d.6。现有四次Read尝试、至多三次Yield、共享工作counter和绝对deadline不增加；未知效果与Write/Flush停止规则不改。原严格first19/second19各21事件/九Ready/额外restore和finish另由F1 2.1.2r验收，其编译源还包含独立d7候选。shared/Audit Start策略、全局普通水位、未来工作预约、维护/终止预留和连续压力仍按各开放项处理。

## 封存结果

Root实际archive-v1 RC0：93个regular成员、压缩10931866字节、单片小于40MiB；[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-capsule-native-recovery-manifest.json) SHA256 `c1838684afab4af43e1691b03bf5db709c1ad983ed0f204f45f8a2c322fa7a11`。重拼、全部member大小/mode/SHA、gzip EOF/CRC、原输入after全部通过，临时完整tar删除。依赖F1归档已随commit `d112dfff`推送；只复制依赖manifest与独立准入记录，不重复其payload。Luna未运行候选map保留，Root排除误加入的8个后续MM-only候选；它们不参加本片验收。归档内本说明保留封存前文本，此结果为后附记录。

独立归档门通过：114固定输入三读稳定，92个payload加MEMBERS.json、完整流SHA/EOF/CRC、17个复用F1成员全部核对。报告51869字节，SHA256 `acc92176b22044d18e018372d12c00692528709ff33b9aaeae1c4b9e210cf829`；Root完整读取通过。归档中的OpenSpec文本按封存历史版本核验，后附结果和随后d7更新不冒充原payload字节。
