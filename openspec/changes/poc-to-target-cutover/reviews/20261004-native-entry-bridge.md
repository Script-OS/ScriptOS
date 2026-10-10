# Native 入口 bridge 逐项复审（2026-10-04）

本轮补审 NATIVE-1、StartupData/EntryContract 和 C5 ordinary Native 接点。确认独立 P2：entry 宏生成的 safe Rust bridge 无条件承接原 unsafe raw parser 的地址/寿命义务。已建立 [native-entry-bridge-rust-safety-boundary](../../native-entry-bridge-rust-safety-boundary/proposal.md)，4项未实施。本轮不修改生产代码、ABI、架构正文或原任务，不重复原 raw trap 项目。

编译前只冻结 `runtime-native/src/lib.rs` 一个原始源文件，并逐字提取原宏；三个 metadata 命令每次前后该源均未改变。中性 Context/failure stub只保持宏所需签名，不解析StartupData、不构造slice或调用trap。随后另冻31份源码/契约清单，28同当时HEAD；不同的是其他worker的ADR index与两份尚未提交的C5设计文档。后采输入只用于只读定位与提案，不倒写为原编译依赖。13份消费者源与HEAD一致，每份有一个原宏调用声明；本轮未构建或执行它们。

## Task/spec 逐项核对

| ID | 对应要求 | 当前实现与证据界限 |
|---|---|---|
| NE01 | ABI v10继承v9.1 §4.4 | Startup ABI仍为2，与KernelABIRevision=10分工；本项不升版或增加decoder。 |
| NE02 | EntryContract首次VU entry | 权威entry给出sealed StartupData VA、exact length/revision、aligned sp与tp；不是任意Rust普通函数调用。 |
| NE03 | `_start`寄存器义务 | 原宏PC-relative建立gp，然后tail到固定bridge，静态未见额外CRT stack/argv；本轮metadata不验证RISC-V指令。 |
| NE04 | 借入parser寿命 | safe `StartupContext::parse`接收`&'a [u8]`，返回同寿命view并检查revision/长度。此处保持原NC24/CF27结论，不报为任意地址安全函数。 |
| NE05 | raw parser合同 | `from_entry_registers`为unsafe，Safety要求kernel StartCommit建立process-lifetime immutable readable range，返回`StartupContext<'static>`。 |
| NE06 | raw range数值检查 | 非零、128..65536及checked_add只是形成slice之前的几何检查；它们不证明allocation存在、初始化或不可变。 |
| NE07 | bridge签名 | 原宏:120生成safe `extern "C" fn __scriptos_native_rust_entry`，直接接受三个usize。确认合同缺口。 |
| NE08 | bridge内部义务承接 | 原宏:127–130调用unsafe raw parser；SAFETY注释只假定首次kernel入口，函数自身可接受同模块的safe手动调用。 |
| NE09 | 默认private可见性 | bridge不是pub声明，但宏展开在调用方模块，safe函数项可在该模块引用；不能将private等同于不可从safe Rust调用。 |
| NE10 | 仅编译观察1 | 原宏不改一字：safe函数直接传入任意数值参数、并返回safe extern-C函数指针，metadata编译RC0；没有执行函数。 |
| NE11 | 拒绝控制 | 只在本地observer原宏签名增加unsafe，保持其余宏字节不变：同一safe调用/指针转换以E0133/E0308拒绝、RC1符合预期；不是产品失败。 |
| NE12 | 合同调用控制 | 同一本地unsafe签名，使用unsafe函数指针和显式unsafe调用，metadata编译RC0；仍未执行。 |
| NE13 | 中性依赖边界 | stub保留unsafe raw方法与failure函数签名，无实际parser或访存。它验证宏的可调用类型，不证明整个runtime-native正确。 |
| NE14 | 实际宏消费者 | 清单含11个SYSTEM bin、contract probe和ordinary content example，共13个声明；cfg/feature声明不等于本轮全部consumer运行。 |
| NE15 | 当前调用事实 | 生产检索未发现Rust手动调用bridge的现有consumer；合法首次kernelentry未被证明失败。P2是公开entry宏的合同，不是已观测boot crash。 |
| NE16 | Rust规则 | 对并非所有输入都安全的函数，应表达额外调用义务；unsafe实现须对任意safe client维持soundness。按一般规则判断，不声称完整别名模型已定。 |
| NE17 | 原raw trap项目分工 | `native-trap-rust-safety-boundary`仍0/5，处理invoke的运行期读写/映射效应；本项处理更早的StartupData入口义务，未改其任务。 |
| NE18 | C5状态区别 | ordinary Native任务3/3为design handoff，明确不是wire/代码/guest/M1完成。后采文档保留这一边界，不因勾选宣称普通app-deps已可运行。 |
| NE19 | 本项验证与清理 | 1条compiler version、3条metadata编译观察、2条strict；0 unit/host runtime tests、0Cargo/RV64 build、0guest。两份rmeta共11473B归档回读后清理。 |
| NE20 | 长期任务边界 | 正式StartCommit、入口寄存器、StartupData mapping、登录/shell与 `/app` `/deps` 继续按真实consumer验收；启动布局由实施任务另行复验，本轮metadata不签署整机出口。 |

## 确认 P2 与最小范围

宏内部从raw地址创建process-lifetime slice的安全前提由原unsafe方法明确要求，但safe bridge的参数和类型没有承接前提。safe Rust可以在宏调用方模块得到该函数项并调用；“由kernel调入一次”的注释不能限制这些调用。原宏与本地unsafe qualifier对照证明类型差异可在原入口表达，无需增加状态对象。Rust语言依据见[unsafe函数合同](https://doc.rust-lang.org/reference/unsafe-keyword.html#unsafe-functions-unsafe-fn)及[soundness规则](https://doc.rust-lang.org/reference/behavior-considered-undefined.html#undefinedsoundness)。

本轮只核一般语言合同与原宏可调用类型，不观测UB、无效访存、跨进程权限绕过或guest崩溃。编译目标是本机metadata；global_asm字节被保留，但未经过assembler/linker，也没有创建可执行镜像。中性stub不是生产raw parser，也不能证明kernel映射/生命周期效果。

## 证据

实际三次编译结果为RC0/RC1/RC0；中间错误仅为预期safe调用拒绝。原宏、完整编译前源、三份观察源码/输出、compiler身份、两份metadata、后采31份清单、两次strict及回读清理记录见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-entry-bridge-20261004/manifest.json)。验证器只读取字节，绝不导入或执行归档代码。69份旧报告的路径盘点只用于定位，不将没有直接路径字符串当作未审计，也不将旧54tests算作本轮执行。
