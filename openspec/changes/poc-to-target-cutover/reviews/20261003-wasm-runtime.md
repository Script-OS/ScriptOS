# 2026-10-03 WASM runtime 与双轨边界逐项审计

源码基线 `4eeec5b43136444f2a256fbe483ab631855cbf2a`。按WASM-1、D46→D91/D92、WASM正文、Native格式选择与FINAL-1核对22项。**确认一个P2机制实现缺陷：旧MVP两个signed division分支对MIN/-1返回成功，未产生要求的trap；已独立立项，尚未修改实现。** 它不在当前正式Native运行链，WASM-1为TODO、Component/WIT及完整validator未实现，M1明确后置该执行轨；不重复为这些已列缺口立项。

本轮5项唯一既有host tests通过：4项受信任MVP fixture与1项manifest外层schema分开。另用未修改源码执行8个生成的有效Core模块，独立Node engine全部验证通过并执行；两个溢出案例确有差异，其余六项的trap/return分类一致。既有测试通过不能抹除未覆盖的边界，也不证明正式WASM、guest或普通应用。

| ID | task/spec 不变量 | 实现证据与限制 |
|---|---|---|
| W01 | WASM-1与M1范围、长期目标分开 | plan WASM-1为TODO；目标先真实Rust Core，再Component/WIT，依赖ASM/LIFE/IPC/PAGER。M1正文明确后置WASM执行轨；本轮没有为它添加M1前置或勾选T1–T5。工作副本文档按捕获SHA读取。 |
| W02 | runtime占位不成为运行支持证据 | `runtime-wasm/src/lib.rs:1–5`只有职责链接与占位说明，Cargo.toml无依赖/API。workspace member是构建骨架，不是Core engine、WASI/Component loader或runtime binding。 |
| W03 | 旧MVP仍是限定受信任机制 | `sos-services/src/wasm.rs:1–16`明确无类型validator、已知模块/子集、固定数组/no heap。它提供parse/run但没有完整Core/Component符合性承诺；正式用户对象不能由这份机制的绿色测试代签。 |
| W04 | 外层包格式不替代执行验证 | `shared::package_manifest`识别WasmCore/WasmComponent，要求ObjectKind/Format匹配、非零profile与EntryContract；Wasm的native/kernel/trap ABI字段必须为0。已运行的schema测试只验证这些声明和无Native字段冒用，不解析/实例化模块payload。 |
| W05 | 同EntryContract选择须锁定而不静默换轨 | manifest同entry各variant须匹配同一contract；当前 `DependencyBindings::native_code_closure:493` 接受所选entry/executable并拒绝非NativeElf，`:767`对RuntimeCode成员也拒绝Wasm。未发现该限定Native closure失败后fallback，但这不是全仓否定证明；通用双轨选择/Assembly锁定仍待WASM-1。 |
| W06 | engine须来自exact RuntimeCode closure | native closure沿已核验RuntimeCode选择，不将Resource/服务provider变代码。已有Native `/deps`装配审计不能代签Wasm应用+engine的trust closure；尚无正式Wasm Store/host context投影证据。 |
| W07 | 一实例一Process与私有状态 | 目标正文要求独立地址空间与Store/linear memory/table/host context。旧service-exec是固定slot9与MM可写块上的一次fixture执行，不能证明普通多实例隔离或combined provider例外已实现。 |
| W08 | 不可信实例化只能在StartCommit后发生 | `service_exec::rust_main:48`等旧PM GO后读取固定cache，并parse/run；没有统一LaunchOperation/StartCommit顺序或module start副作用后的正式D90证明。目标的InstantiationFailed/Ready门保持；不把旧PM创建模拟为正式draft实例化。 |
| W09 | 当前模块来源是固定bring-up输入 | `exec_protocol::MODULE_LEN:500`固定131字节，`service_exec:67`直接从0x89400000映射读取；boot旧run.sh手写同一module并QEMU loader装载。其只读cache和固定VA不提供Package Store/Assembly当前选择权，本轮未运行旧boot脚本或QEMU。 |
| W10 | parse最小检查不等于validator | parse检查magic/version、已支持section结束、固定容量、函数/code数量和type index；table/global/start/element按声明跳过，部分合法特性不执行。这个明确子集不能被提升为validator corpus全过，未知/重复section及指令typing完整政策继续在WASM-1设计。 |
| W11 | 入口与数据初始化不同于Component实例化 | `instantiate_data:795`以切片/checked_add检查数据区间，run先核对min memory，再选run/首个func export。没有Component linking、WIT资源表示与post-StartCommit start执行；slice数据拷贝不能代替实例化副作用合同。 |
| W12 | 正式memory.grow须消费commitment | 旧代码由caller提供固定memory slice，不实现memory.grow/多内存，service-exec只清零固定64KiB窗口。本轮旧短内存测试通过仅证明MemOob路径；MM commitment、pager和growth失败回收继续按原任务。 |
| W13 | signed division溢出必须结构化trap | `wasm.rs:1189–1193/1238–1242`只检查零再wrapping_div。i32/i64 MIN/-1有效模块当前均parse成功、返回Ok(5)，独立engine均trap；这是支持面内确定偏差，立[P2 signed division项目](../../wasm-signed-division-semantics/proposal.md)。[Core数值规则](https://webassembly.github.io/spec/core/exec/numerics.html#op-idiv)规定该商不可表示；不以validator缺失或旧fixture受信任掩盖运算错误。 |
| W14 | division与remainder的边界不同 | 两位宽除零均在当前源码返回Error::Trap，普通8/-2返回；MIN%-1控制可返回，不能把division的溢出拒绝套到remainder。8例观察只比较trap/return分类，未覆盖正常商/余数全部数值，更非完整整数指令corpus。拟修正任务要求通过捕获import校验具体结果。 |
| W15 | import只是host表示，不自动成为capability | 当前run向闭包传func index/参数；`service_exec:145`把所有接受的调用按fixture映射putchar，debug_assert idx0不是正式interface鉴权。module/field/type校验和当前generational typed handles绑定继续WASM-1；旧直接syscall绑定已有删除门，不另造adapter授权表。 |
| W16 | ambient print与WASI stdio/random/clock分开 | `sos-services::syscall::putchar:1422`用旧SYSCALL_PRINT ecall，kernel旧trap分派该编号。它不消费TerminalSession/stream grants，也没有WASI random/clock/preopen adapter；不能把WASM42输出称为正式WASI或typed stdio。目标无ambient fallback要求保留。 |
| W17 | HostCallWait/取消不能由同步闭包代签 | MVP import是同步FnMut，值栈/frames运行于当前host调用栈；没有把continuation交给真实IPC/WaitCore并响应原CallContext deadline/cancel的执行证据。当前IPC与Wait通过报告仍不填Wasm host-call集成门。 |
| W18 | CPU调度与guest fuel各有职责 | run只累计已执行指令，不提供有限fuel/checkpoint/yield/cancel；fixture精确74只为已知程序证据。当前kernel调度审计不能代替runtime恢复语义，未来fuel也不能代替kernel抢占或唤醒阻塞host call。 |
| W19 | trapping后的终局仍必须由原lifecycle闭合 | 旧execute_module诊断后回报PM，再走固定PID exit_request/process_exit；panic或fixture计数不匹配则spin。它们不等于WasmTrap/InitializationFailed→D90的正式唯一终局与服务Ready/资源关闭；继续原WASM-1/FINAL-1迁移，不新增兼容路径。 |
| W20 | SSA/checkpoint内部约定不冒充公共ABI | 目标正文要求block live values、caller continuation和exact IR revision恢复测试。当前placeholder/MVP栈机没有这份IR，不凭模块字段或caller slice声称checkpoint符合性；该后置设计不新增M1实体或预算。 |
| W21 | 真实命令、失败与声明分别计数 | 5项声明最终各实际通过。Cargo共3次尝试：MVP RC0通过4项，首次metadata因缺少Cargo/libtest分隔符RC1且0项执行，正确argv补跑RC0通过1项。原失败输出保留；首轮runner在错误后修正过，实际argv以journal/stderr为准，不能将空列表的all_passed=true计为成功。源码/HEAD在各运行期稳定。 |
| W22 | 修正最小范围与历史删除门分开 | 只为两个signed division分支的同因机制错误立项。旧注释仍写62条/128字节而真实fixture为74条/131字节，这是历史说明差异，记录为迁移上下文，不为两个旧注释另造change。其余formal gap已有WASM-1，不据本轮host观察扩展为启动/登录/shell或`/app`/`/deps`已运行。 |

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/wasm-runtime-20261003/README.md)保存输入SHA、5项声明、物理源码切片、三次Cargo尝试及原始日志、8个有效module字节/生成规则、未修改源码observer与独立engine执行结果。Atlas只作scoped结构导航，缓存line存在偏移（如native closure）；报告按当前物理源码定位，不以local incoming调用列表证明整仓无consumer。

未改OS的Rust实现、ABI、锁文件、权威正文或原task勾选，没有签名/guest/QEMU、真实Rust Core target或Component运行。两份本轮专属Cargo缓存分别113,096/72,444KiB，清理成功且路径不存在；observer的551,240-byte自有binary亦删除。OpenSpec严格校验和链接/范围检查只验证审计与PROPOSED计划，普通Native登录、shell、应用和`/app`/`/deps`仍由既有C5项目推进。
