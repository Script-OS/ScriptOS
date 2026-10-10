# F1 Package 输入：producer14 严格 SYSTEM9 首次启动

原 `verify-formal-m1-system-qemu.py` 未修改，以实际 producer14 工件运行，timeout 为1800秒。外层实际 RC0、912.765秒；guest receipt 为 PASS、911.821秒，GDB/QEMU均RC0、无timeout/提前退出/输入漂移。21条事件包含角色1–8、11的九组canonical Ready request/reply，同一原frame/PC只前进4，随后真实`post_nine_restore`和`finish`。

本门只确认这次SYSTEM9首次Ready及后续restore。2.1.2的原盘重启、完整query生命周期及原应用consumer尚未验收；普通Start、login、shell、/app与/deps、A3压力和完整M1保持开放。此前300秒和900秒的八Ready timeout不能由本次完成推定为死锁，也不能据此认定d3修复造成通过。

本包保留实际启动写入后的96MiB `run.raw`，SHA256 `02d5949a2f0054e7b0483f264accac4f40d940db5e0dd94aa7f972dbc3574f7e`，以及全部原observer/配置/命令/日志/request/receipt/events和外层runner。原17个producer输出、633项host29源码与67个guest直接producer输入，引用d3已提交manifest `468b3280aecd7ff1cd4d892568633ce5052fef45db630c9c09d544f23e94d42e`，不重复存储。工具路径、版本、mode/size/SHA和固件由原before/after输入绑定；没有读取或复制私钥。

Root v2离线adoption实际RC0：回放原pure strict reducer，复核十二组真实compiler receipts、633历史源码、67直接producer输入、实际ELF symbols/entry和所有原输入事实。主要receipt SHA256 `d19957e45073f8563d16b6700c8b39e8d68bf9de8310ab7948bc84aebb27e4d9`。v1离线import在guest证据目录生成过一个47287B Python cache，已只删除该自有缓存并恢复v1 runner至原执行hash；十二个原guest文件未改。两版actual输出及cleanup历史均保留，v2禁止写bytecode。后续Raw d4修改与此历史工件分开核验。

## 实际封存

Root archive-v2实际RC0：48个tar成员（47个payload），5,257,202B单分片；完整重组SHA256 `04bc0db09d9d1870cf32797c1955ab403ed1b8f5157b763c5dc64bff6be2994d`，逐成员type/mode/size/SHA与原始source前后核验通过，gzip完整读至EOF/CRC并检查103,065,600B tar stream，临时完整tar已删除。见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261009-f1-package-system9-manifest.json)与[分片](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261009-f1-package-system9.tar.gz.part-001)。归档时三个后续Raw产品文件已变更，历史633源仍完整匹配frozen host29/producer14，实际运行与两版adoption发生在该变更前。独立review的v47 journal已签署有限门，SHA256 `c2b6d301b5b785b576679c2d2e4bf9109246e3d814d97b2f6c5caf03a11f41ec`。
