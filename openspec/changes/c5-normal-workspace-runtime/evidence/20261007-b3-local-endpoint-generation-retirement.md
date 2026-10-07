# 原 local Endpoint 的 RawHandle 代际退役

父提交 `c67a2a16a5030334a9edf4350e32a17f41088429`。本片关闭原3.1.6的既有 local Endpoint 生命周期债务，独立于前片3.1.5的 peer 准备。生产修改仅一处：原 `destroy_zero_ref` 在 `RawHandle::GENERATION_MASK as u32` 退役，普通代际仍沿原 Arena 复用。

## 原 owner 与实际反例

原 local Endpoint 创建用24-bit RawHandle generation 产生 revocation stamp；最后引用归还却直到 u32::MAX 才 Retired。最后合法代际归还后，旧逻辑留下 generation=0x01000000 的 Vacant，原 first-vacant allocation 会先选该槽，在 RawHandle 编码时返回 ResourceExhausted，遮挡后续合法空槽。原 peer 分支在前片已使用正确边界。

新增两项控制复用原 Arena/WaitCore/ObjectAccess：

- `endpoint::tests::local_endpoint_last_raw_generation_retires_releases_wait_source_and_skips_slot`：在最后合法代际创建 local Endpoint，归还唯一引用后核原 WaitSource、旧 identity/stamp 失效，再实际创建下一个 Endpoint，核退休槽被跳过、后一槽 generation1 可用并 typed 归还。
- `endpoint::tests::local_endpoint_nonmax_generation_releases_and_reuses_slot_without_ref_overflow`：原 references=u32::MAX 的 retain 拒绝且计数不变，恢复实际唯一引用后归还，原 WaitSource/旧 identity 失效，同槽 generation+1 重新创建并归还。

## 固定来源与红绿证据

`source-baseline`、`source-baseline2`、`source-final` 每版各668声明输入。baseline2 的 test module 前生产字节与父 c67 完全相同；baseline2→final 只有上面一处生产条件修改，test module 完全相同。final owned endpoint.rs 为176066B，SHA256 `c004b9281e505856abe8ec3a5967b2ad3db42af7af451d9850d6e50d297017e9`。规范文档/tasks 后续单独固定，不把其后续编辑称为 Cargo 冻结输入。

| 实际 gate | 结果 |
|---|---|
| baseline，原生产+两项测试 | RC101，1pass/1fail；先在 Retired 断言失败，后续 allocation 尚未执行 |
| baseline2，原生产+同一功能反例 | RC101，1pass/1fail；实际 next create_unpublished 返回 ResourceExhausted，后段成功断言未执行 |
| final default kernel lib | RC0，1082pass/0fail/4ignored |
| final formal-m1 kernel lib | RC0，1222pass/0fail/4ignored |
| final JSON RV64 SoS release lib | RC0，实际 fresh=false artifact |
| OpenSpec strict、owned diff check | RC0 |

所有 Cargo 串行执行于本片独立 target，项目 nightly2026-07-20、jobs2/incremental0/offline，完整 argv/env/RC/stdout/stderr、binary 与前后输入 hash 保留。实际 native features 为 formal-m1,c4-memory-import，使用原 targets/scriptos-rv64.json 与 build-std；不提供完整 kernel ELF、stack chain、资源 freeze 或 guest 验收。

M1 binary56701960B，SHA256 `4a0fb2655a8caf96df1288a0b916f593edd084fe9b7fbdc71b6b42f2f16b2059`。Native rlib23327336B，SHA256 `add807f2b17b489263bc83e66d70628e865bcf095523cbd14b3b2ae2d30f61fc`，另保留实际 rmeta 与 dependency maps。

## 独立复验

review NoCargo/NoRustc 直接运行 frozen M1 binary：2项新控制、原 peer 最大代际控制与原 local publication 对照，共4 distinct exact，每项RC0/1pass/0fail/0ignored；完整668输入和binary前后稳定。final exact JSON SHA256 `237bde838682393a69e10beb646b7578189a523579dd33a69545d86fa05638f8`，独立报告 SHA256 `c19eca180bb02633c4f5bb8d4fee11a381450424ae1a980f6c1bf867be0fbb40`，QA11/0。独立实际 LLVM metadata 读取父c67/final库均RC0；emitted EndpointAuthority release480B、is_boot_provider及两个BootObjectRouter release0B均不变，destroy_zero_ref未独立emit，不推导完整stack chain。冻结1387 files/95781252B逐hash/mode核验后复制到archive。报告核的是规范候选；本段复验记录补充后规范最终值另外固定。

## 独立审计债务

review NoCargo/NoRustc 对原 Boot Device owner 发现类似源码反例：reserve_boot_device 用 RawHandle24-bit 编码，尚无 activation attempt 的 BootReserved release_reference 却到 u32::MAX 才退役。普通 Device mint 的 revocation 来自 lease，与 boot 分支不同。该发现仅为源码推导，固定原五项源码/报告/hash 保留在 archive；尚无实际边界 regression 或 native/guest 验收。已记录独立 `2.3-boot-device-reservation-generation-retirement`，修改前须理解同一 DeviceSlot 全部 generation 来源和 Vacant/activation/归还路径，本片不改 Device 产品。

本片没有改变 RawHandle 布局或引入 registry，也不打开 peer local route/receive/Wait/publication。原 B3 runtime export、Wired/admission/两端 RPC、终态/取消/unknown/peer death 与完整 M1、NORMAL4 producer、物理 resource freeze/双 guest 仍开放。

## 归档与磁盘

实际源码、两版红灯、final完整 suites/native artifacts、独立 review、规范与日志放入同名 tar.xz；逐 member 验 bytes/hash/mode 和内部 hardlinks。归档验证后仅删除本片 /tmp/scriptos-b3-local-endpoint-generation-target-20261007，验证与 evidence 无 inode 交叠及删除前后 evidence payload 不变。前片 frozen evidence、foreign WIP/index/targets 保留。archive hash/cleanup/push 与远端 exact receipt 在外部 checkpoint 中记录，避免向冻结归档追加。
