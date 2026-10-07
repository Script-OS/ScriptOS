# 原 Boot Device reservation 的代际回收

父提交 `2915b51eb7c74185d7d768d6f4a831e3b7c27f8c`。本片关闭独立 `2.3-boot-device-reservation-generation-retirement`，沿原 DeviceAuthority/DeviceSlot 处理既有生命周期债务。

## 同一 Arena 的可复用代际

原 reserve_boot_device 直接将所选 Device ObjectRef 编码为 RawHandle，生成 boot grant revocation；RawHandle generation 只支持24bit。普通 mint 的 ObjectRef generation、HandleTable 的 RawHandle generation、普通 grant RevocationStamp 与 HiveBase lease generation 是独立事实，普通 mint 并不直接用其 ObjectRef 构造 Native handle。RevocationStamp 为两个u64，不能称为32-bit lease stamp。

Boot publication 在原 exact driver/workspace/address-space/table gate 后清除 boot_reservation，之后沿普通 D90 收尾。原同一 DeviceSlot 的三处最终回收却均直到 u32::MAX 才退役；任何一处都能留下不能再次用于 boot reservation 的 Vacant，遮挡后续合法空槽。

因此本片统一这个原 Arena 的可复用代际上限：DeviceSlot::after_final_reclaim 在 generation>=RawHandle::GENERATION_MASK 时 Retired，否则 generation+1；原 BootReserved 归还、Revoked receipt-consumed 末引用归还、D90 receipt commit 时 references=0 三处复用它。每个重新可用槽都满足 boot 的编码合同。此规则也约束普通 Device 的槽复用；没有为 boot 留第二 registry、持久 marker 或独立空槽池。普通 grant stamp 和 HS lease generation 不受此规则解释。

所有原 admission/reclaim gates 保留：activation attempt 未清除时 BootReserved return 拒绝；Live boot Device 未 publication ack 时 retain/release 拒绝；Revoking/未消费 D90 receipt 的 Revoked 不提前回收。Attachment/DMA pin/Invocation 等其他内部u32身份域未批量修改。

## 固定源与实际红绿

baseline/final 各668声明输入。baseline 的 test module 前生产字节完全等于父2915；baseline→final 仅 device.rs 变化，整个 test module byte-identical。final device.rs289454B，SHA256 `a003ca0052c7489c0d9ac71379275785fbc869f0354b8a727c407adfdca1fe37`。规范/tasks 的后续闭环文字单独固定，不把它们称为 Cargo 构建时的冻结文档。

新增三项控制复用原 Devices、receipt/released 与真实 revoke/reclaim APIs：

- `device::tests::device_generation_boot_reserved_max_return_retires_before_next_boot_reserve`：最大合法 boot reservation、绑定 attempt 拒绝归还且原 reservation/stamp 全等、exact aborted operation 清除、最终归还、旧 identity/stamp 失效、实际下一预留跳过末代槽。
- `device::tests::device_generation_revoked_final_handle_release_retires_max_before_boot_reserve`：普通最大代际 Device 从 Live 经原 begin revoke/released/finish/preflight/commit D90 receipt 后释放末引用，再实际 boot reserve。
- `device::tests::device_generation_revoked_zero_refs_before_reclaim_retires_max_at_d90_commit`：原 Revoked 引用先归零、receipt 尚未消费时保留原 journal，随后 commit D90 receipt，再实际 boot reserve。

三个测试在成功预留新 slot1/generation1 后才检查旧 Retired，并 typed 归还新对象。旧实现实际三次均在 next reserve_boot_device 返回 ResourceExhausted；没有把后段 Retired/新槽成功断言当作已执行。没有手写假 Live/Revoked 绕过 D90。

| 实际 gate | 结果 |
|---|---|
| baseline 原生产+三个新控制 | RC101，0pass/3fail/0ignored；三项实际 next reserve ResourceExhausted |
| final default kernel lib | RC0，1085pass/0fail/4ignored |
| final M1 kernel lib | RC0，1225pass/0fail/4ignored |
| final 原 JSON RV64 SoS release lib | RC0，fresh=false artifact |

Cargo 串行执行于独立 own target，项目 nightly2026-07-20、jobs2/incremental0/offline，完整 argv/env/RC/stdout/stderr、binary 与前后668输入 hash 保留。实际 native features formal-m1,c4-memory-import，targets/scriptos-rv64.json/build-std。M1 binary56720184B，SHA256 `6f51553554fa8a29a0c9f794b87812563c24eba5cb880c5560236b88cac6e0f5`。

实际 Native rlib23328292B，SHA256 `3f2708c286e5f195d750c04a99bdfb0bfe5de5e35242229c22d90cc6547036d9`；保留其 rmeta/dependency maps。不推导完整 kernel ELF、startup stack/BSS、物理资源 freeze 或 guest。

## 独立复验

review NoCargo/NoRustc 直接运行 frozen binaries：baseline 三项 distinct exact 各RC101，实际 next reserve ResourceExhausted；final 三新+原boot return/activation/DMA 三对照，加两项原D90 receipt/ref ordering，共8 distinct exact各RC0/1pass/0fail/0ignored。完整668输入、binary前后稳定，副本逐hash核验。final六项结果JSON SHA256 `60bb83ffb34387d8703b249a60654f6171640d4c9253f5fda1df3427f2e81474`；另两项D90原对照日志随archive保留。

独立报告6758B，SHA256 `b98663e9bf47e94689554ebb4750611087d56e1aa4af85c1d4c56d4482e42277`，最终QA30/0；native/规范QA1389/0。实际 LLVM 读取父2915/final库的 selected emitted frames不变，record_device_released768B及release/reclaim-preflight/router0B，仅为具体 emitted function metadata，不推导完整call-chain或generic未emit帧。冻结1421files/99616605B按bytes/hash/mode稳定复制。独立规范核的是候选；本段补充后最终norm另外固定。

## 范围与归档

原审计 source-only finding 与只读 owner census/测试草稿保留，具体修复的验收以本片真实 baseline/final 运行和独立复验为准。前片 local Endpoint3.1.6 及 frozen evidence 不重写。B1 完整启动资源/唯一9+4 producer 与两kernel source、B3 Wired/export/admission/dual RPC/terminal、guest仍沿原开放任务完成。

同名 tar.xz 保留 source/binaries/native/logs/规范与独立 review，逐实际 member 验 bytes/hash/mode/内部 hardlinks。归档验证后仅删除 /tmp/scriptos-boot-device-generation-target-20261007，验证无 evidence inode overlap、清理前后 payload 不变。foreign WIP/index/targets 保留，archive/cleanup/commit/push/remote exact receipts另存外部，不向冻结归档追加。
