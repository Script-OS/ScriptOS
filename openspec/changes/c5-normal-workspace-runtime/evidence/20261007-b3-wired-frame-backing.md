# B3 原 handoff owner 的本地 copy 背板

固定生产 parent `37492aa98b05ae7a31b8c328c7898e13244c2530`。本片沿原3.1交付本地copy storage及复制门，完整Wired channel/queue/RPC仍开放。

## 原 extent 与映射

原 `prepare_handoff_page` 已从唯一FrameLedger取得一个完整2MiB BootFrameLease，并scrub全extent。reservation record的4096B visible prefix是原mailbox合同；`mapping_backing`仍核原exact workspace/epoch/record/lease，返回完整extent，不改为resident lease或另一个allocator。

前三个4KiB页继续用于mailbox/resident scratch/DMA。shared原private placement固定其后TX/RX各17页：region各69632B，最大canonical request为65952B。没有新增physical allocation、quota、persistent字段、queue或pending owner。原SoS bootstrap在sealed supervisor branch里仅映射前37页，原控制前缀及TX为RW、RX为RO，均U=0/NX；其余extent bytes无VS alias。RX由HS通过自己保有的physical backing写入。原G-stage仍保留原2MiB private leaf，本片没有将剩余页称为不可由guest kernel寻址的HS-only queue。

placement碰撞门覆盖完整37页；range容量按原feature增加一个只读range，原table页数计算及总量门保留。两个range仍位于同一L0格，host fixture实际required/used table pages均为原8，没有增加物理table allocation。这个fixture使用原None source/合成kernel plan与内存页表，不能代签authenticated M1 source producer、实际Native M1 entry或硬件隔离。

## 原 reservation 的 byte API

HS只读取本地TX到调用方提供的bounded storage、写本地RX并清完整unused tail/roundpadding、在调用方关闭传输phase后scrub本地两区。每次先核原live lease、固定region与最大长度，再volatile/fence复制；超限/quarantine不产生部分effects。不接受foreign HPA/GVA或caller选offset，不借出guest slice，不在生产函数栈上放整帧数组。

调用方仍须证明本次local kernel停止且自己持有transport phase。这些方法尚无production exchange调用者；本次source trap不构成peer暂停证明，不能用它直接改写运行中的peer RX。copy/scrub不认证origin、不发布queue、不消费seq或ACK、不mint普通Buffer/Invocation，也不退款或释放lease；原Drop/quarantine保留全extent。

## 实际门

| 最终输入/门 | 实际结果 |
|---|---|
| 原HS resident exact，harness-v3/source-final2 | RC0，1 passed/0 failed |
| SoS M1 host lib suite，source-final2 | RC0，1234 passed/0 failed/原4 ignored |
| SoS default host lib suite，source-final2 | RC0，1089 passed/0 failed/原4 ignored |
| SoS JSON RV64 formal-m1+c4 release lib | RC0，fresh=false/build-finished success |
| HS JSON RV64 formal-boot+c4 release lib | RC0，fresh=false/build-finished success |
| RX清尾单因素control，source-control-tail2 | RC101，0 passed/1 failed |

HS harness保留原FrameLedger/frames/WorkspaceMemory完整模块，reservation生产prefix及整个原resident test为exact byte slice；仅hart/CSR/legacy layout/console/platform形状为host adapter。最终v3 slice实际81297B，来自source-final2的94052B reservation（生产prefix61913B）；harness内原样保留的初版EXTRACTION.md描述preflight/80868B旧slice，仅作历史文档。外置 `logs/harness-v3-extraction-{erratum.md,final-facts.json}` 校正实际边界、SHA与counter归因，不改已绑定harness。实际test使用host分配的2MiB-aligned RAM与原全extent leases，不是fake frame ledger。覆盖0/1/4096/4097/65952B复制、短frame清尾、roundpadding、65953B拒绝且输出/RX不变、quarantine拒绝，原两个physical locals的TX/RX及前三页分离、账目/records保持，原后续lease/Drop/quarantine检查继续执行。它是max-size byte pattern控制，不是typed请求、实际channel publication或RPC。

SoS原alias testcase检查全部37页exact GPA、权限和上下邻页无映射，RX无W；新增TX-only/RX-only placement overlap控制在PTE commit前拒绝。host页表bytes与两库构建不证明Native trap、hardware并发隔离、完整ELF/stack链或guest。

清尾反例只把HS `write_channel_rx_from` 的loop上限从完整region改为source length，其余667输入、全部tests与最终源码相同。最大frame的roundpadding实际残留sentinel，原assert失败；这是最终门的单因素控制，不是历史parent功能red，也不代表全部scrub/终态分支反例。

早期harness-v1因遗漏原FrameLedger tests依赖的WorkspaceMemory模块编译失败；v2补原模块后，新的peer sentinel未在旧whole-RAM zero检查前清理而失败。最终v3只修host夹具收尾并保留该旧检查，同时核完整handoff backing为原FRAME_BYTES；HS production prefix与预检全等。旧配方、源码、receipt/binary及失败日志均保留，不能当作产品red或最终green。SoS另外仅整理test-only DMA imports，最终门均绑定source-final2。

## 保全与剩余范围

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b3-wired-frame-backing.tar.xz)保存各668-input source groups、harness版本/切片、实际argv/env/RC/stdout/stderr与retained binary、两侧RV64 rlib/rmeta。`logs/final2-source-checks.json`核当前/最终三个Rust、其它665输入、完整反例tests和harness执行前后未变。最终SoS rlib23350818B，SHA-256 `a1222b120037041973db5d2bd5d65481b6dca6c6e6ece2aabcc5ab4281c74488`；HS rlib3957670B，SHA-256 `19a0a7a1c5ce6a5540f5147097b7538698be9b3afa65df55865e046df16f3fdb`。

独立review实际执行两个SoS exact正控、原HS resident exact正控及同一HS清尾反例：3 distinct green/1 expected red，另85 binding/result checks与28 source/build checks均为0失败，不计入产品test数。冻结review为65files/4102829logicalB，报告12308B，SHA-256 `04afa7eee93fd36bf5030b400db5cbf166aec16d9ea5eb6bcd64bf72bc1d8f94`；root保全副本前后逐项核mode/bytes/SHA相同。首轮leaf QA的schema/phrase观察错误及更正均保留，不算产品red。归档实际61994932B，SHA-256 `5897abba6231233098b74ef8b2cfdf535864bc48a830b1f4eba897a4c3d0cb2d`；逐项核4200 payload及3408 hardlinks，manifest SHA-256 `a9dbb873bdf90b097d47ed7e15d15d37c42574cb314190cbbcc18390a6d99df7`。核验后仅删除本次target的1165files/978265275logicalB，evidence无inode共用且清理前后全等；有限3.1.9已闭合。commit/push/exact remote实际回执在冻结归档之外。

protected current pair、authenticated origin/sequence、真实两侧Invocation/Buffer Borrow/Reply与独立deadline/Audit/budget、queue/control预留、cancel/ACK/unknown/death/D90、完整SYSTEM9/NORMAL4 producer、Native M1 admission、完整ELF/resource freeze及guest继续原3.1/M1，Native peer业务发布继续拒绝。
