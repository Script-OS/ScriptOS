# B1 2.3-device-test-fixtures：修复原测试前置

固定父提交 `dff91a7fb60d3d12b5b3b308653c44b665212bed`。只改 `device.rs` 的 `cfg(test)` 模块：原 production prefix 逐字节等于父提交，不修改 device admission、lease/route 冲突、floor 或 stop 语义。

三个 stop/DMA 夹具把旧 epoch7 请求改为原 `live_test_device` 实际首个 grant 的 epoch1。PLIC duplicate source 拒绝应保持已经激活的 enable-word bit32/priority1，测试改为核保持原值。stale activation 夹具删除把 source5 改成唯一 source6 的变异，使两个 prepared token 真正对应 source5；第一项激活后第二项 stale commit 必须拒绝，原 lease slot0 保持 Prepared。双 physical claim 夹具先注册完整 inventory，再取原 candidate floor 并激活；不在 floor 生效后注册新设备。另修复同一测试模块的重复 Vec import 和两处已不符合 shared ID constructor 的 arity。

Luna 在独立 scratch 复现七项旧行为：每项 exact 单测 `0 pass/1 fail，exit101`；修复后七项各 `1 pass，exit0`。各次 argv、已记录 env/exit 和原日志保留。Root 用受控 stable1.98.1/C4、locked/offline、原 serial recipe 重跑模块套件：**206 pass/0 fail，exit0**。七项 final test names 均在该 suite 中实际通过。5项 composite 模拟机控制仍按前一已验收片独立进程隔离，本次不重计；不是整个 workspace 或 guest 验收。

scratch device 与最终 product 除一个非-RV64 host `Err` 推断类型注解外字节相等。其余原 allocator/ledger/source/inventory/resident 模块与原 host 桥接在 archive 保留；未用桥接放宽产品控制。206日志、exact CLI/env/exit、63 raw `.d`、271项 input hash（missing0）、fixed/final device 与 cfg(test) 边界证明、全部 scratch/lock/patch、七项因果日志保留。未改 repo compiler inputs 与父提交逐字节相等；helper锁32个非自身 identity tuples 与原锁相等，不宣称不同 feature/workspace 的 dependency array 全等。不是 process-level read trace。

本片只关闭 `2.3-device-test-fixtures`。原 M1 sealed-source 投影、actual producer、启动资源 freeze、B4 NORMAL activation 和 guest 控制继续 Pending。保全 source/depfiles 后删除自有 scratch Cargo target：627 regular files，删除前 **230039552 allocated bytes（约219MiB）**；不保证 APFS shared/snapshot 物理回收量，未清理其他 agent 的目录。

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-device-test-fixtures.tar.xz)：715088B / SHA-256 `56844abbc4f46ffb30dadf6e5a9e331ae5604dab3db6bfe12b2920ed50ff20f9`；183普通成员/182 payload/6268719B，所有member及manifest严格回读相等。归档内report为固化前draft，本文件记录其归档hash。
