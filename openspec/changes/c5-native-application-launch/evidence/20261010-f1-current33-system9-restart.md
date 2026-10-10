# F1 当前 producer33 同盘重启

2026-10-10；task 2.1.2r.1，仅验原 strict SYSTEM9 九 Ready 与额外 restore/finish。

## 实际结果

同一 producer33 / Source60 的635份源：原首轮436.933秒PASS；本轮从其实际停止盘复制的新盘同盘重启630.129秒PASS，actual RC0 / session71402 / chunk `3809cc`。原driver内耗时628.693秒，GDB RC0、无timeout/提前退出、输入前后稳定。每轮21事件：九组canonical Ready Success、同caller frame和一次PC+4，以及post-nine restore/finish。

mandatory首轮receipt pin为 `dd21d3432cd004bda250a108317b3ef88cdd68a66f8ef8d520fd4253a343538e`；seed完整100663296B SHA `0a7655a7061c71feb3025cd5f1444c86db1883e851c47c366766807d81df835c`。Root完整核父12文件集合/字节/mode不变、当前635源与实际producer相同及67个原driver绑定的producer输入，重新执行原纯strict reducer。Root readback actual RC0/chunk `91ddbc`；不重跑guest、不改父receipt或历史producer23失败。

## 可携证据

[JSON](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-current33-system9-restart.json)保留实际事件、命令收据身份、父12文件精确引用及当前停止盘事实。[单片归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-current33-system9-restart.tar.gz.part-001)为103741B，SHA `30e1163787d93d9b851075fc3fe674e8c9a8a6ae0e31bf416b3bca2a5ec3da84`；19成员、展开401402B，含本轮全部11非raw文件、外层4文件及Root runner/reader/validation/archive-builder。Root逐成员完整bytes/SHA/mode、exactset、gzip CRC/EOF与零尾核验通过，actual RC0/chunk `22e90e`。两个100MiB磁盘仅按完整身份保留在外部证据目录，未复制进仓库。

首轮11个非raw父成员与Host60/producer33/source/static输入复用原[A3 d11 manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261010-a3-package-raw-start-retry-manifest.json)的精确成员引用；其中四个历史Host33元数据按[显式代际更正](../../c5-durable-audit-delivery/evidence/20261010-a3-package-raw-start-retry-host-generation-correction.md)只作历史事实，不能代替当前Host60绑定。

## 验收范围

本轮只更新当前同盘重启的窄门事实。它没有直接观察Raw WouldBlock重试，也未构造Native容量拒绝、caller Buffer canary、同provider恢复或普通Start。2.1.2、package-query-memory-lifecycle 2.2、A3压力及完整F1/F2/M1保持开放。原driver/observer/reducer及1800秒预算不变；无Cargo产物新增。
