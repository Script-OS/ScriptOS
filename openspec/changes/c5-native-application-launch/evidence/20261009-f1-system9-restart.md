# F1 2.1.2r：严格 SYSTEM9 同盘重启

原 gate 新增 `--restart-from` 与 mandatory `--restart-receipt-sha256`，把前次真实完成的 PASS、同代 producer/源码/ELF/工具、原21事件和退出后的磁盘固定为本次输入。父目录先固定全部12项身份，同一次 receipt bytes 用于 SHA 与解析；复制前、QEMU前和结束后再次核对原完整成员集合、字节及 mode，禁止把变化后的 seed 提升为新基线。新 QEMU 只写新复制盘，原 observer、strict reducer、九 Ready 和额外 restore/finish 保持。

## 实际验收

最终 validator 的21项正反测试实际通过；包括错 pin、旧代、partial/FAIL、盘漂移、非规范事件、冻结代码漂移、验证/复制竞争，以及父目录新增/删除/替换。保留执行的原 helper/test、命令、退出收据及日志。Unit-v4 receipt 的 scope 仍写“19 tests”，实际 stderr 为21项及 `OK`，按日志计数。

| 当前 producer19 / 634项源 | 首次 | 同盘重启 |
|---|---:|---:|
| 原严格门结果 | PASS | PASS |
| 内层耗时 | 835.396秒 | 1155.235秒 |
| 原事件数 / 成功 Ready | 21 / 9 | 21 / 9 |
| GDB / QEMU cleanup / outer RC | 0 / 0 / 0 | 0 / 0 / 0 |

每个 Ready 在同一公开 saved frame 回复，PC仅前进4字节，Success且零payload；随后完成额外 restore和finish。原1800秒预算不变。两次均绑定67个实际producer输入、真实ELF/dep-info/generated includes、固件及工具，source before/after与当前producer19完全相同。首次停止盘为100663296字节、SHA256 `4f2115fc25845e4648fc0976fff23cc8cd681599eeb186af5ddc0b0ed8a40eba`；第二次初始盘逐字相同，mandatory首次receipt pin为 `5e873f26854446eb1b8906963e5b57838105217decaad1884e837f26c971e1e5`。父12文件在重启结束后全不变。第二次停止盘SHA256 `e7484f7c09026748cbc801463d52637b51c5bcbb74446339c18976bc90774c79`。

Root双运行完整readback实际RC0，独立first/second准入三次读取分别通过；second固定748输入，report SHA256 `456344dbde787adb89ef2b784433ffb935360be3970a3ce285d11adf11f6c4e5`。second外层scope误写“first-v18”，实际argv、父12文件、seed与receipt pin一直是first19；停止原件保留，另附更正。

## 工件和归档

随档完整634源码使用真实host38快照；producer19原20调用/17产物与mandatory13根Native栈门、kernel51/bootstrap/restore-prefix/HS门均保留。host36的kernel1251/0/4、services322/0/0与host38的services325/0/0分别绑定自己的实际源：仅两个Package文件不同，不能混为一次host执行。当前HS静态123552/131072、bootstrap64272/65536、kernel最大236720/507904、restore-prefix0；Package126976/130800、Raw65472/131072、Audit21840/65264、Assembler29744/131072。

原68个producer host dependency库共102154173字节逐字相同，复用已提交A3 Native stack-plan归档的确切成员；固件249856字节复用已提交A2归档成员，依赖manifest及分片身份固定。封存采用不超过40MiB分片，重拼SHA、每个regular member大小/mode/SHA、输入after稳定及gzip EOF/CRC全部核对，临时完整tar在验证后删除。归档manifest见[记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261009-f1-system9-restart-manifest.json)。

Luna草稿v1/v2作为UNRUN历史保留。Root封存前修正错误cohort、HS输入及旧host19源码快照；v2快照有29项当前源码差异/缺项，最终改用host38的634项逐一匹配源，并补入最终driver/test源。该准备错误未改变产品或严格运行。当前编译源包含独立d6/d7的候选修复，其有限背压恢复按原各项另验；本项验收不替这些工作签字。

仅关闭2.1.2r。完整Package query/memory lifecycle、A3动态压力、普通目标、launch/login/shell/app/deps、完整2.1.2与M1继续各自处理。

## 封存结果

Root archive-v2实际RC0：1148个regular成员，压缩流64522843字节，两片分别不超过40MiB；manifest SHA256 `2cc07f5f83b3d792e73e8a16992724c20eac9536c10c486829e15cb95d0990e8`。全部成员和重拼流核对通过，gzip读到EOF并校验CRC，原输入after稳定，临时完整tar已删除。archive-v1在封存前读取复用固件依赖时误用字段名，KeyError发生在创建WORK/分片之前；原失败脚本及日志随档保留，v2按依赖实际schema更正并执行。

独立归档门ACCEPTED_FINITE_F1_ARCHIVE：1860固定输入三读稳定；1147个payload和额外MEMBERS.json、全部流及CRC核对通过，634归档源与host38/current/producer一致，host36仅两个Package源不同。报告753956字节，SHA256 `2779bc5a9a4fc870ff0913d2a544eb708850e896433878d1ccddcaf0450acb10`，Root完整读取通过。复用依赖归档完整流核验，独立reader按其名称规则排除两个pkcs8库名称，未声称逐项读取其payload；Root封存前已核完整68项。归档内本说明保留封存前3806字节版本，当前末尾封存结果和独立验收是后附记录。
