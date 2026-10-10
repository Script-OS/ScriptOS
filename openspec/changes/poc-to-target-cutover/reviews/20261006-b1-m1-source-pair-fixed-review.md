# B1 M1 source 读取、双 kernel 批准和父 source 封存：固定输入审计

固定产品提交：`6f8102dfedf05503272be66714c06f70ff959be6`，父提交 `5f0b22b16216d22a1eb2bd06527530e748e50a6c`。本轮结论是这段前置链路通过独立 host 复验及 RV64 库构建；没有确认需要另行修复的新产品缺陷。B1 2.2、2.3、2.5 保持开放。

Root 没有修改产品实现。审计仍沿原 OpenSpec B1：确认新问题才记录和拆分，现有未交付 consumer 不重复立项，也不混入本片。

## 按 task 和 spec 核对

| 原要求 | 固定实现和审查结果 | 验收范围 |
|---|---|---|
| B1 2.2；source §1.1：实际 kernel pair 必须符合完整 Manifest，不能只核 bundle 自一致 | `BootMachinePolicy::from_m1_manifest` 从同一 checked workspace profile 取得两侧 revision、固定对象索引和 pair digests。`M1KernelApproval::verify` 分别检查 SYSTEM 36/37、NORMAL 16/17、唯一对象位置、实际 bytes digest、plan revision 和 image mapping 长度 | 本片通过。有效映射是合成字节；没有新构建两份真实 kernel ELF，也没有证明唯一完整 provisioning |
| B1 2.3；source §1 和 D124：authenticated prepared attempt 决定 exact source allocation，payload 先等 durable InFlight | 原 opaque allocation permit 只增加私有格式 ceiling。M1 `reserve_selected_source` 核 authority 当前 prepared state 与 admitted I/O；读取 wrapper 必须核当前 committed state，同一 queue epoch 与完整 selected identity | 代码和 scripted WRITE/FLUSH→read 集成通过；真实 disk durability 未在本轮验证 |
| D124：读取不能混用 source owner 或扩大受保护槽范围 | v1 和 M1 tickets 都绑定实际 reservation epoch；M1 再绑定 source identity 和 boot attempt。共用 checked block geometry，限制每次 transfer 为 4096B，finish 在 poll/copy/retire 对账成功后才写 exact source prefix | 旧 epoch ticket、错误 queue、非法 offset、五类读取错误和末块 unsigned tail 检查通过；未扩张任意 LBA API |
| source §1/§4：完整 source 认证、两侧批准和 DMA quiesce 在 immutable parent 发布前完成 | M1 seal constructor 在持有实际 Prepared reservation 时重算 source/pair，核 typed quiesce 的 resource/queue epoch，再调用原 `seal`。失败返回原 reservation 与 quiesce receipt，不先把 owner 丢掉 | 实际 host backing/原 FrameLedger 的 byte 与 owner 转换通过；quiesce receipt 在 host 中由脚手架模拟 |
| source §4：父 source 由唯一 owner 持有，不能套用 v1 whole-source terminal | Move-only seal 进入原 `BootSourceLeaseAuthority::M1Sealed`。旧 presentation、materialization、aperture 和 materialized/rollback preflight 都拒绝 M1；sealed Drop 沿原 reservation quarantine，不 scrub 或归还 free pool | 本片通过；还没有 local loan、合法 M1 parent release 或 VM fence |
| B1 2.3；source §4：两份 VM-local borrow、成功/rollback terminal、unused-normal abort、父释放 | 当前状态只持有 immutable parent。原 source owner、kernel/private handoff 与 device source-closed gate 尚未迁移 | 未完成，继续原 B1；不得把 sealed parent 当作两 VM lease 闭包 |
| B1 2.3/2.5；source §4：实际 grants、Foundation/seed Ready 和失败回收；双方 acceptance 后才提升 LastGood | 本片没有连接 M1 raw_boot、两 kernel handoff、初始 grants、seed lifecycle 或两侧 durable acceptance | 未完成。旧 raw_boot 仍是单 kernel 路径，本片不激活它消费 M1 |

周边审查还读了原 reservation 的 allocation/seal/preflight-close/commit-close/Drop/quarantine、原 v1 source terminal、device quiesce 与 generic driver grant、shared kernel plan parser/image bounds，以及现有 materialization placement/resource preflight。pair gate 负责批准实际字节，后续物化仍须执行原 placement/resource 检查；两者不能互相替代。

## 独立复验及测试层次

Root 从固定 Git 取得 264 份输入，共 8,200,427B。完整保留 HiveBase/shared/VirtIO 源码、workspace metadata、peer compiler inputs 和原 task/spec；每份 snapshot 与 blob/mode/长度/SHA256 对账。peer 归档的 132 份 repository compiler inputs 也逐项等于本提交，共 4,776,576B。

Root 从已核对归档取 standalone `m1-source-host` 脚手架，只把 repository 绝对前缀改为冻结目录，Cargo.lock 不变。设备 completion、disk read、quiesce、hart/HS-Bare/console/legacy layout 是 host 模拟边界；source reservation、FrameLedger、frames、boot-store、boot-block、platform、workspace_memory 都直接编译固定原模块。全部 global owner 用例串行运行。

| Root 命令 | 结果 |
|---|---|
| stable cargo test --locked --offline，host c4-memory-import，--lib -- --test-threads=1 | 128 passed / 0 failed / 0 ignored |
| 同一 host，--no-default-features，--lib -- --test-threads=1 | 114 passed / 0 failed / 0 ignored |
| 原 HiveBase cargo build --locked --offline --release --lib，formal-boot,c4-memory-import，riscv64gc-unknown-none-elf | RC0 |
| 原 HiveBase cargo check --locked --offline --lib，默认 features，riscv64gc-unknown-none-elf | RC0 |

合计 242 次 test executions、129 个 distinct test names。共同测试不重复计为独立 case。129 项分布：boot_store 24、boot_block 12、boot_reservation 3、FrameLedger 20、platform 23、workspace_memory 43、脚手架原 control transaction 3、source integration 1。新增仓库测试是三个 pair/source gate 测试和两个 reservation 测试；其余是周边回归。

三个 pair/source 测试使用 synthetic canonical bundle、model root objects、有效 synthetic kernel plan/image，以及直接安装的 committed state。16 个反例遍历两个 VM 的批准 revision、plan/image digest、plan revision、索引、mapping bounds、image length 和 W+X；每份 source 都重新计算摘要、重新签名，并先确认 envelope gate 成功，再确认 pair gate 拒绝。这证明批准门区别于自一致 parser，不能宣称这些纯字节测试执行过 WRITE/FLUSH 或物理 reservation。

两个新增 reservation 测试使用 host aligned allocation 和原 ledger/authority，检查 fixed M1 ceiling 接受超过单 bundle 64MiB 的 visible length、whole 2MiB extent rounding、完整 backing scrub、epoch mismatch、永久只读、close preflight 无释放副作用及 sealed Drop quarantine。大容量 permit 来自仅 cfg(test) 的构造器；production permit 仍来自本格式 authenticated prepared attempt。测试没有生产超 64MiB 的 actual approved envelope。

一个 host source 集成经过原 reserve→WRITE/FLUSH commit→read/poll/copy/retire→seal→retain：旧 reservation epoch 的票据不能写新 backing；五类读取失败保持 source bytes；末块尾字节留在 scratch，不进入 exact source；错误 quiesce resource/queue 和 source digest 返回原 Prepared owner；错误 source authority 返回原 seal；M1 parent 不开放旧 v1 terminal；丢弃后原 extent 仍非 free 且未 scrub。测试显式清除 scripted pending request 和最后拆除 host test ledger，属于测试结束操作，不是生产失败恢复或 quarantine release 证据。

四条 Root Cargo 命令均 RC0，没有本轮 Root Cargo 产品失败。受控 stable 1.98.1、offline/locked、独占 target、incremental=0、jobs=2、stack=64MiB，清除继承的 SCRIPTOS/flags/wrapper/profile 配置。TMPDIR 也在 Root 独占目录。完整 argv/env/stdout/stderr 与固定 hash 见归档。

## 编译输入与失败历史

Root 实际保留 90 份 raw `.d`，逐项回读 104 份固定 repository compiler inputs、251 份 external hash-only、1 份 generated host lib source；target-generated=0、unresolved=0，2 个 host test binaries、RV64 rlib 和 rustc 共4项仅记录 hash。standalone `src/lib.rs` 按其实际 m1_source_host depfile owner 解析；没有用任意最后一个 depfile cwd 猜测。

264 selected inputs、132 peer repository joins、104 Root actual compiler joins 是三个不同集合。external registry/toolchain 只做 hash 回读，没有全部 vendoring，不宣称 hermetic 或外部 bytes 永远不变。

peer 归档保留初期非 test host recipe RC101、集成 helper lifetime RC101 和修正后的过程日志；最终 raw depfile closure 只对应最终输入，不能把失败日志混算进最终 242 executions。Root 初期 WIP inspection 的不存在路径和未匹配 evidence wildcard 也已记录在 `preliminary-review.json`；它们是 metadata lookup 过程，不是产品/Cargo 失败。Luna 的初步 WIP 盘点与固定元数据 QA 分开保留，WIP 指纹稳定不等于固定验收。固定元数据 QA 最终24项全通过；首轮把262个唯一 Git blob误当264个manifest路径数而误报，首轮收据保留，随后改为逐路径核对通过。这是 QA oracle 修正，不是产品修复。Root 首次归档前置错误假定 QA 有 `success` 字段，记录 KeyError 后按实际 `failure_count` 和24个 `checks[].pass` 核对；该失败发生在归档及删除之前，未运行 Cargo 或修改产品。

## 下一步仍沿原 B1

local source 的 offset 只承诺 4096B alignment，原 source aperture 的 2MiB leaf 不能直接当作两个 VM-local bounded mapping。下一片须核只读映射是否覆盖 header 或另一 VM 字节，保持 exact VM/workspace/local bounds/source epoch，并核资源预算。

各 VM 的成功 terminal 要联合 local aperture revoke/fence、Bound→Frozen 和 exact release ack；rollback 要联合本地 cleanup、typed rollback ack 与 Failed。未使用 normal 的整代 abort 不能伪造 kernel receipt。父释放必须等两项合法终态、全部 reader/DMA 关闭，重试不能重复 release。SYSTEM 不得等待父 backing 释放才推进 PM。

原 device generic grant 只接纳 Unleased 或 BootstrapSourceClosed；M1 parent 目前保留 quiesce receipt，不能为打开旧 gate 提前 scrub/free 父 source。retained parent 下的 formal driver grant 必须在原 B1 owner 中给出完整已认证、不可变、旧 I/O 已关闭的合法交接事实。实际 raw_boot M1、两个 handoff/kernel、完整 producer/unique provisioning、资源 freeze、seed failure/Ready 和 guest 继续验收后，才进入用户要求的登录、shell、普通 `/app` 和 `/deps` 主链。

## 回读与磁盘清理

[Root 固定证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-m1-source-pair-fixed-20261006.tar.gz)：3,487,891B，SHA256 `5f479dff02ff5237a11ac3c59bb65918eaf4da78e58d1e8109671ca3fa8d6209`；687 个普通文件成员，686 个 indexed payload，总 payload 16,599,533B。`payload-manifest.json` 的长度/SHA256 已逐成员回读。pre-cleanup durable archive 与加入 cleanup receipt 后的 final archive 是两个不同 identity，收据分别保留。

归档与独立 QA 通过后，只删除 Root 独占 `/tmp/scriptos-root-b1-m1-source-pair-review-20261006-6f8102dfedf0`（canonical `/private/tmp/...`）。删除前逐 inode 复核 1043 个唯一文件，logical 215,106,575B、allocated 217,985,024B，其中 Cargo logical 206,870,420B。保留 repository scratch snapshots/logs 与提交证据；没有删除 peer/foreign target 或读取私钥。final archive/report QA 与 publication readback 在固定 tar 之外，属于后续控制元数据。

本轮交付是 original B1 source 前置的审计进展。整机启动、登录、shell、普通应用、`/app`/`/deps` 和整个 OS 审计目标仍未完成。
