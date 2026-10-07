# B3 稳定帧副本字节前置

固定 parent `f739626bf3452178ef8c587ae67906fb43792478`。本项仅闭合 3.1.12：原 control reservation 的 unsafe 字节操作与原真实 lease/FrameLedger 测试。一个 Rust 文件增加 102 行，669 构建输入中其余 668 个保持。未新增 lease、页、queue 或 pending owner。

同一已计账 2MiB control lease 的 guest-unmapped 尾部 `[151552,221184)` 提供 17 页私有副本。先核原 TX 上限 65952B、live backing 和完整 control lease，再 volatile 复制、清零未用 padding；HRTB callback 只借用私有 slice。callback 正常返回（含业务 Result::Err）后擦除整个 69632B span。没有固定 64KiB 栈 array；泛型 R 和未来 callback 的实际栈需求仍须沿原 HS 栈门核验。

unsafe 前置要求原真实 trap/current ingress 已停住本地 sole writer，核 exact G-stage prefix/zero tail 与当前 lease，阶段内不得 resume 或改变/release backing/G-stage。原缓存 peer record 的 `validate_trap_provenance` 不证明 peer 此刻 Stopped；本项没有 safe wrapper、生产 snapshot 调用、doorbell selector 或跨 running-peer RX 发布。HRTB 只限制安全引用寿命。生产 panic abort 不恢复 guest，本方法不承诺 host unwinding 的清理。

## 实际有限验证

直接在 macOS ARM 编译原 hivebase host test，RC101/4.384936542s，被既有 `sbi-rt` 的 43 个 RV64 register/asm 编译错误阻断；日志与 669 输入保留，不将此称为新产品测试失败。复用此前 control G-stage 验证的 11 文件 host adapter，仅替换 source 路径与 standalone package 名；硬件/assembly extraction 范围与原文件 SHA 保留。

adapter 沿原 `workspace_arena_uses_real_lease_bytes_and_terminal_ownership`：RC0/6.091999208s，1 passed/0 failed/0 ignored、209 filtered。同一测试中 0/1/4097/65952B 四轮 callback 检查私有地址、内容、padding 零、TX 后续 host 修改不影响副本、业务错误返回后全 span 擦除、邻接字节/peer/private tail/原 ledger 不变；超限与原 quarantine 后拒绝且 callback 不执行。四轮不是四个独立测试，host-own 字节变更不证明运行 guest 可并发写入。

仅在独立副本把 post-callback zero store 改为原值 writeback，其他 668 输入与 copy/padding/bounds/proof/callback/test 不变。相同 exact 测试实际 RC101/6.127027500s、0 passed/1 failed，在完整私有 span 清零断言失败。没有改产品或测试来构造反例。

实际 JSON RV64 hivebase `formal-boot,c4-memory-import` release 库 RC0/12.315001042s，原 target/build-std/profile，Cargo `fresh=false`。这是 native 类型编译，不声称 actual HS callback 栈、Stopped 硬件证明、双 VM 调度、Wired/RPC 或 guest/M1 已完成。当前没有生产 callback。

四次原执行的 stdout/stderr、argv/env、执行前 runner 副本/SHA 与输入 maps 保留。最终 host 与反例 runner 对 Cargo target name 使用了 hyphen package 名，漏自动保留规范化 underscore target 的 binary；原回执不改，补充 readback 沿实际 Cargo JSON 从本项未清理 target 保留两实际 binary，并核 SHA/fresh=false，没有重跑。RV64 原 rlib/rmeta 同核。候选、反例、host adapter 与当前源码前后输入全等，单因素范围读回通过。

独立只读 review 的 29 项绑定检查、Luna 独立 16 项均通过（不是新增测试数）；固定 leaf 25 文件/283824 logical B，两 round、复制前后与本项副本的 path/mode/bytes/SHA 全等。报告 6126B SHA-256 `490ba1825c53e5acd419adb0c879298740ce96e2693cc17e68c4b2c50fc23180`，freeze 12646B SHA-256 `0f16175bc82e4eda6689816184d18886b5a8bfb7d08a702f91f1bc6926dd1b0b`。原 standalone host 依赖与 native 产品依赖的差异明确保留，不代签硬件/栈。归档 `20261007-b3-stable-frame-snapshot.tar.xz` 实际 7063520B，SHA-256 `dcf7bdc90cb3dded9abfdf6165899165024826ab19fe0354ada07c2b10a73192`；2097 payload/1369 content+mode hardlinks 逐实际 member 核验，manifest SHA-256 `04db8b8e03ebb6dbf55733d67179caa969d84a6adaf063fc40b68d266e537f7f`。归档验证后仅删除本项 target 的 1032 文件/393736204 logical B，与证据无 inode 重合，清理前后保全 payload 全等。冻结 payload 不再修改，cleanup 回执在仓库外。最终 tasks 勾选后原 OpenSpec strict 重核通过。原 3.1 的实际 trap/current-owner 安全封装、双 VM entry/return、receiver authority/admission、terminal/cancel/ACK/D90、独立 Budget/Audit/deadline、Wired/RPC 与 M1 仍开放。
