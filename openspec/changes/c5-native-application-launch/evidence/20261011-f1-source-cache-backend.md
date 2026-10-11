# 普通 source 的 HS cache backend

状态：仅 `.3a.1` 的 HS backend 已实现，有限 Host/Native 门获独立 v248/v249 接纳；原 `.3a`、F1/F2/E2/M1 继续开放。

## 实际改动

原 HS WorkspaceMemoryJournal 与唯一 FrameLedger 增加 CacheResident，未增加第二个 cache ledger。
Prepare 保留真实 lease 和未物化 resident demand，不增加 Preserve；实际 Materialize 才扣 resident。
只接受原 Committed VirtualReserve 的完整 object/mapping/range，base_page=0，且无其它 live backing owner。
Prepared Abort 归还其原 lease，不产生 resident/Preserve 退款。

Seal 全范围核 exact lease、原 owner tags、所有 resident bits 和 current RW leaf，再将真实 G-stage leaf 改为 R/RX，撤销 W/D，完成 translation fence、执行页的 instruction fence，最后发布 Sealed。
Sealed replay 保持原状态、数据、GPA/epoch 与费用；不能 Abort/ACK/Decommit。
Release 全范围预检实际 leaf，撤销/fence/scrub 后归还 exact lease，只减实际 resident，不退 Preserve；旧请求不能复活新 lease。
匿名 Native op7 的 encoder/decoder、kernel ingress 和 MM bridge 均拒绝 Seal/Sealed。
唯一私有 wire 已硬切 v6，规范与活跃接口索引同步；历史 v5/Native-v10 记录保留。

## 实际验证

同一 654 产品源 map：`e0b6494651620dfb3aa4b34455fa202a7d48bd4d64a7412af9dc1e2455e0469e`。

| 实际执行 | 结果 | 原 receipt |
| --- | --- | --- |
| shared Host v2 | 487 passed / 0 failed / 0 ignored | `target/evidence/ordinary-source-cache-backend-host-v2/receipt.json`，126318 bytes / `3bac214f822c7c5b3690d19a64deddfac1b0e0f39fa770305716e1af167fe325` |
| kernel formal + services Host v3 | 1298/0/4 + 399/0/0 | `target/evidence/ordinary-source-cache-backend-host-v3/receipt.json`，168854 / `9e2e0ec466ce8f4b8fed4d05d3279ad83d7794bdb96e04c4dd3a3f8ec0b742d8` |
| 原 HS journal/FrameLedger direct Host harness v1 | 67/0/0，含4项新 cache 边界测试 | `target/evidence/ordinary-source-cache-journal-host-v1/receipt.json`，126049 / `cc58e32ddcb3615b5bad03aee794179ff3cf49f5d85831a5dc0f1b78853ef40c` |
| Native78 原 producer | RC0，199.552秒，20 calls / 17编译产物（1个host Mach-O + 16个RV64 ELF），源码前后稳定，Native13 stack proof PASS | `target/evidence/native78-source-cache-backend-producer-v1/receipt.json`，2270 / `e35bac076d10e5ab1205ccd2054fae4f05ba78a9ae4067e80224777f1834b349` |
| Native78 原 kernel/HS 静态门 | 两侧原53根、bootstrap与zero-frame restore通过；HS stack及原contract tests通过 | `target/evidence/native78-source-cache-backend-static-v1/receipt.json`，12807 / `a8197baad5bd5f50cf7ab9147183b01b6d1d419278ceddf05a5364c47ca0fac6` |

SYSTEM bootstrap65200、NORMAL65344均在原65536内；HS123568在原131072内，未扩大预算。
Native KernelABIRevision 仍是15，本片不分配公开 source tag/operation。

Host v1 因 runner 重复 --lib 参数拒绝，零 test；Host v2 的 HiveBase 整 crate 编译因官方 SBI 固定 RISC-V 寄存器拒绝，没有 HS test。两次失败保留且未重跑/覆盖。
Direct harness 直接引用原两个完整模块，没有 authority 类型替换或 SBI 模拟；首次 offline 生成的 Cargo.lock 与 workspace 30项 dependency name/version/checksum相同，该 lock 为6790 bytes / `9102c179a8d9688c35b4b098c539fc9e41441e4b536bda4b91cb35dbd7fd6b42`。原 request/harness pins 不改写。

Host 不执行实际 HFENCE/fence.i；新增真实 aperture fixture 未在 Host 整 crate 运行。
Native 成功证明实际生产代码编译和原静态预算，不证明该 cache 操作已由 Guest 发出，也不证明 G-stage 指令效果。
Package 内容验证、source/backing keeper、typed Close/transfer、原 MM operation/charges、current-MM sealed-request Begin/Query/Cancel及真实 Guest 均继续实施。

## 磁盘与保留

本轮 Host cache 一次清理639303109逻辑bytes，原测试二进制、日志与receipts保留；
`target/evidence/ordinary-source-cache-host-cleanup-v1/receipt.json`，5186 bytes / `37771fb16bae27240254efa77ce6b24e1b3e4dedff9dbd27683e7d9d7046b001`。
Native78 实际工件在 `/tmp/scriptos-native78-artifacts-20261011`；未删除外部 WIP、共享 registry 或先前证据。
本页只引用代码/tools/logs/ELF/rlib与实际metadata，不复制 SOURCE、raw image 或私钥。

## 独立有限复审

原 Host v248 报告 `target/evidence/root-f1-boot-issuer-joint-review-v248/ordinary-source-cache-backend-host-review.json`，65913 bytes / `0e181792752adc5812556ac775ac3271d0e4515d89c56538c0a84742b2b3be71`，实际2251 passed/0 failed/4 ignored、原4执行源map和清理后真实二进制一致。

Native/checkpoint v249 报告 `target/evidence/root-f1-boot-issuer-joint-review-v249/ordinary-source-cache-backend-native-checkpoint-review.json`，522924 bytes / `77068c8515ba058a533d35ab7141e759c1cfec73199c142a507a38765aca3d44`，接受有限HS backend/Host/原Native静态门。185个完整读取+3个仅stat的Native proof输入、139 proof输出、13根原SP与预算、原两侧kernel门、HS预算与13项原脚本对抗测试均核回；实际交付compiler的66完整layout块与Native77逐项一致。

首个doc gate v1真实OpenSpec strict与17-owned diff均RC0、输入稳定：`target/evidence/ordinary-source-cache-backend-doc-gate-v1/receipt.json`，115100 bytes / `05ac3701b96c91283c67d434d6c6e824c9f8f07c2fdaa7312ef2bd703ea558d9`。该门绑定当时pending任务与旧“17 ELF”表述；后者已按实物纠正为17编译产物（1 host Mach-O +16 RV64 ELF），不改原runner/receipt、不重跑producer。最终完成记录另外作新doc gate。

Native78 exact compiler outputs/.d保全后，仅本轮owned Cargo cache已一次清理1651570933逻辑bytes；保留1019项actual输出。`target/evidence/ordinary-source-cache-native78-cleanup-v1/receipt.json`，505521 bytes / `15314bee91ceb094f04d8a7a5c190fdcf6cdc267cc1a02a0fcef0442cb906ec2`；原允许工件逐项hash稳定，SOURCE/raw payload只核stat而未读取/哈希，原A目录保持。
