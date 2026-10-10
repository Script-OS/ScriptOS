# Formal trap 汇编与 Rust 接缝逐项审计（2026-10-04）

基线 `1c6fd8439fb6be66f5a3059d2d91c21f655231a0`。此前 scheduler/time 和 Native uaccess 报告已核对调度状态、copy/fixup 和部分汇编文本；本轮展开正式 `formal_trap.S` 的完整334行、实际 binary 注入点、frame/CSR/continuation 接缝与已有 artifact gate，按当前 Native ABI v10.0 继承的 v9.1 §2、ABI-1/CORE-1 条款核对20项。**未确认新的实现缺陷，不新建修复项目，不改产品实现、规范正文或 task 勾选。**

本轮首次补的是原汇编的实际寄存器往返证据，而非再运行一遍文本断言。19个输入在编译、链接、disassembly 和QEMU的全部执行前后无漂移。完整 OS 审计继续；此证据不能完成 BOOT-1、Native 用户执行或 C5 登录/shell/app/deps 门。

## 执行证据的准确范围

原 `formal_trap.S` 仅按其既有参数替换 placeholder，由 LLVM clang 编为RV64 integer对象；没有改任何指令模板。该对象与明确隔离的测试入口和汇编 stub 链接，在QEMU virt、rv64、1 hart、32MiB、`-bios none`中实际运行一次，RC0并输出唯一PASS行。7条命令包括两个版本查询、两次assemble、link、disassembly和一次QEMU，不计为7项产品测试；本轮没有运行Cargo或原Rust tests。

fixture用M态建立PMP/Bare环境，再进入S/U：原 restore leaf先从测试frame进入U，第一次ecall经过原trap entry，逐槽核31个GPR保存及hardware `sepc/scause/stval`。stub只改frame的a0..a3与sepc；mask helper故意使用caller-saved临时寄存器，再经原restore leaf返回。U代码独立捕获全部31个GPR，第二次ecall核结果、其余槽保持、`sepc+4`、kernel stack、sscratch/sie与mask。这是一条真实机器执行fixture，**不是31或62项独立测试**。

此处没有HiveBase HS/VS/VU入口、Sv39/G-stage、seal、real Device pending或Rust dispatcher。publication/storage offsets、terminal scratch size和runtime anchors是fixture参数，不是production Rust offsets或资源预算证明；测试栈仅4KiB，不能代签formal的256KiB stack或240KiB调用深度。`formal_active_sie_mask_rust`被固定返回0的stub替代；其它Rust continuation和uaccess checker只链接fail stub、未调用。UART/test-exit是测试机外设，不是正式console/shutdown服务。fixture ELF是普通测试工件，没有签名、BootGeneration或服务权限。

RISC-V trap会记录SPP、将SIE复制到SPIE并清SIE；SRET根据SPP返回并恢复SIE。用户态的interrupt准入与supervisor的SIE语义不同，因此仍须核独立`sie` source mask，不能把清SIE单独当作VU不受中断。[RISC-V 官方 supervisor说明](https://riscv.github.io/riscv-unified-db/manual/html/isa/isa_20240411/chapters/supervisor.html)

## 逐项核对

下列行号来自冻结快照。`asm`=`crates/sos-kernel/src/formal_trap.S`，`rt`=`crates/sos-kernel/src/formal_runtime.rs`，`bin`=`crates/sos-kernel/src/bin/formal-c3.rs`，`gate`=`crates/boot/verify-formal-abi.sh`。ABI指当前v10.0继承的v9.1 §2；历史ABI引用是现行合同链，不引入兼容decoder。

| ID | task/spec 合同 | 实现、判定与证据界限 |
|---|---|---|
| FT01 | 正式入口与legacy机制分开 | bin:1–2/116–173单独注入formal trap；旧main的entry.S/P1/P2并非本轮执行入口。原legacy迁移/删除仍归C6/C7，不能用本轮S/U测试宣称旧dispatcher已退役。 |
| FT02 | frame只有整数状态与三个hardware事实 | rt:143–177固定repr(C)、size0x118、align8、32槽及CSR offsets；bin从同一Rust常量注入。没有把satp、Process或stack owner塞进用户寄存器frame。fixture按此frame布局检查，但未编译production Rust storage layout。 |
| FT03 | `sscratch`来自唯一supervisor-owned栈 | asm:45–55第一条csrrw交换sp/sscratch；0进入idle分支，1进入uaccess分支，普通值进入normal。正常往返实测使用独立supervisor stack；其他分支只静态审查，没有以用户SP访问frame或把marker当第二种用户domain。 |
| FT04 | 借用x5以前先做可信16-byte spill | asm:81–87仅在取出的kernel stack顶部保存原t0和user sp，再清sscratch；用户GPR还未被破坏。fixture真实保存31槽通过，独立U capture又核return。spill发生在SPP/frame gates之前，符合ABI明确允许的两次可信stack store。 |
| FT05 | 身份门先于第一次frame写 | asm:89–103先核SPP=0、spill栈与current top相等、context nonzero/align8；之后才写x6/x7。gate:1923–2016检查真实指令次序。fixture只覆盖合法门通过，不称已执行所有错栈、坏context或S-mode重入拒绝。 |
| FT06 | x6/x7不能被提前当scratch | asm:105–112先存原t1/t2，再由可信spill恢复x5与x2。全部31项按明确offset写入；fixture31项保存通过。原source字符串test覆盖排序，但不是此前真实寄存器执行证明。 |
| FT07 | 原ra/gp/tp及callee-saved完整保留 | asm:113–135保存其余整数槽，259–288恢复；gp/tp不充当temporary CSR或frame authority。实测用不同值核全部31项往返。正式Rust codegen/PIC、TLS或extension class仍须原artifact/launch门，不由汇编stub证明。 |
| FT08 | sepc/scause/stval不能被当temporary槽 | asm:136–141直接读三项hardware事实，写入0x100/108/110；frame stores共34项，gate逐项核对。fixture实际user ecall观察8/0及exact PC；未执行page/access fault、外部IRQ或真实uaccess fixup。 |
| FT09 | handler进入关闭中断的kernel domain | asm:142–152清sscratch、sie及SPIE；rt:5237–5258再核硬件/当前execution，包括exact sstatus和kernel SP。fixture真实检查相应bits与sp，但没有运行Rust身份认证函数。 |
| FT10 | dispatcher用current Thread的对齐kernel stack | asm:155–162重新读current top，拒0/非16对齐，再call正式dispatcher wrapper。fixture检查到达stub时SP为独立kernel stack top；production256KiB、跨handler调用深度和stack guards沿已有栈门，本轮没有新的预算证明。 |
| FT11 | syscall和fault/interrupt按hardware原因分流 | rt:5175–5190只从frame.scause/stval分类；ecall要求8/0，外部IRQ要求interrupt-bit|9/0，其余synchronous走fatal分类。rt:11114起先核current route/hardware再按原因处理；只静态核接口和入口，不重审全部service handlers。 |
| FT12 | continuation先验证，effect后只提交一次 | rt:5192–5207核nonzero/even/低canonical sepc及checked+4；5211–5229只改a0..a3和prepared continuation，blocked只改PC并拒旧prepared重复提交。fixturestub手动模拟四槽/+4；这些Rust helper本轮未执行，既有scheduler report的测试仍是独立历史证据。 |
| FT13 | restore前重新投影Device source mask | asm:230–242先call helper、立即写sie再读context；rt:4702–4742从唯一pending Device事实派生mask。fixturehelper固定0并主动clobbercaller-saved寄存器，证明后续frame restore不会漏出这些临时值；没有证明real pending IRQ重放或Device权威。 |
| FT14 | 返回status强制VU与integer-only状态 | asm:243–250使用exact `0x000c6702`清SIE/SPP/VS/FS/SUM/MXR并置SPIE；gate:2248–2290核相同mask及次序。fixture入口尝试置该mask的bits，真实返回/再trap后masked bits断言通过；WARL/未实现bits不构成dirty→Off转换证明，也没有FPU/vector指令或跨Thread扩展状态测试。 |
| FT15 | 先装exact kernel top，再恢复全部用户槽 | asm:251–288核current top非零/16对齐，写sscratch后恢复31项，x5最后并紧接SRET；gate要求33次相关context/sepc/GPR load、零store与一次helper call。fixture真实restore31项通过，四个result槽与其余槽逐项比对。 |
| FT16 | uaccess marker branch不碰未经认证frame | asm:57–65恢复exact marker与原kernel SP后跳公共checker；现有uaccess.S与Native uaccess报告持有cause/PC/SUM/外层CSR恢复合同。本轮checker是未执行fail stub，未将marker分支的静态核对冒充真实fault恢复。 |
| FT17 | 普通/PM terminal先切idle stack再进Rust | asm:184–221分别核sscratch、关闭中断、核scratch armed或PM pointer非零/16对齐，然后切栈。普通terminal scratch owner与PM transaction/source寿命沿原D90报告；fixture未执行这两条路径，也不代签撤销或回收receipt。 |
| FT18 | fatal idle与resumable idle为不同生命周期 | asm:296–327前者关闭中断、循环generation exit后WFI，后者arm dynamic mask再开SIE/WFI；idle trap67–79只允许timer/external。rt:5029–5068重查idle publication、SPP/SPIE、sie、sscratch/satp与generation。静态接线一致，不声称真实TIME/IRQ/SMP矩阵或poweroff。 |
| FT19 | 汇编参数和release artifact分别有证明责任 | bin注入Rust-derived31 offsets及storage witnesses；gate核symbol pairs、PC-relative field anchors、spill/restore与terminal tails。fixture只替换原参数，不修改template；其地址布局、4KiB栈和假的未用size anchors不得转成正式工件证据。本轮没有运行完整verify-formal-abi.sh或构建真实kernel ELF。 |
| FT20 | 原机制、替代桩和当前验收等级分开 | 19输入、7命令、一个S/U机器fixture完整保全；源码字符串/hosthelper、当前原汇编执行与正式HS/VS/C5链分别说明。未确认新缺陷、不新增权威实体或修复change；当前正式登录/shell/普通 `/app`/`/deps`仍需既有C5–C7 runtime证据。 |

## 交付与复验

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/formal-trap-20261004/manifest.json)保存原19项输入、fixture generator及原command/output、parameter substitutions、fixture源码/链接脚本、对象和测试ELF、disassembly、Luna机械核验、scope drift、严格OpenSpec验证与独占工件清理记录。原Rust `formal_runtime.rs` SHA与scheduler审计的已归档输入相同，便于定位已有测试；不据此声称完整当前feature graph已经重新编译。

Luna机械检查器首次错误地要求generator包含字面串 `PMP/Bare`，而真实配置由PMP CSR写入、satp=0及metadata表达。修正条件后检查通过；首版JSON被覆盖且没有单独首轮stdout，已如实记录这个证据保全不足。没有修改fixture输入或重跑QEMU，不能把检查器误报记为产品失败。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/formal-trap-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/formal-trap-20261004/verify.py --current
```

只读verifier不调用编译器或QEMU。默认核冻结证据；`--current`另核审查source范围并列输入漂移。所有实际执行只使用本轮owned fixture/工件目录；未占用原QEMU磁盘、GDB端口、签名材料或其他worker的Cargo缓存。本轮审计交付不改变任何原实现或task状态。
