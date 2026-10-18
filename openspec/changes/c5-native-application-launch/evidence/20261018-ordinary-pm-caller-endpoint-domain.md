# Assembler 调 PM：使用调用者的本地 Endpoint selector

基底为 `4abcdb78e10300b1e65af1c59f9fe1224e0ddb1b`，对应既有 F2 / 2.1y.3a 的 `ORDINARY-PM-CALLER-ENDPOINT-DOMAIN-01`。

## 合同与最小修复

RawHandle 只在所属进程的 HandleTable 中有意义。机器把 PM Endpoint 的客户端发布到 Assembler slot6/gen1；PM 自己的 provider selector 则位于 root_count+1。Kernel 分别在 caller/provider 表 resolve，再核 ObjectRef、route、StartFact 和实际身份。

原 Assembler 在 LA StartPrepare 成功后用 PM provider helper 构造调用目标，把 SYSTEM slot10/gen1 当成自己的本地 Endpoint。产品仅在原调用点改用已有 `assembler_pm_start_handle()`，删除 root_count/provider/fallible 分支，1行替换14行、净减708B。没有新增 helper、接口或表；原72B StartPermit Move、deadline、retain Invocation before close、Wait/TakeResult/Close 和 LA 生命周期保持，Kernel 授权及原预算不变。

## 原 Guest 红态

只读证据在 `target/evidence/m1-20261018/ordinary-post-prepare-stale-v1/`。v5只在映射到role11的LA成功后扩选后继公开CapInvoke帧，不读descriptor payload、private Rust或opaque Source/raw/key，不改变原producer/verifier链与cleanup。

实际824events/339pairs全部同frame/sepc/PC+4。LA334 Success，335关闭160B Buffer成功、336 Clock成功、337 Snapshot72成功；338实际Endpoint Start的target为type1/slot10/gen1，返回StaleHandle3。339 descriptor Close成功，随后role11以Stale3/StageAssembly14进入原stop。原FAIL/GDB1/QEMU0、非timeout、输入metadata exact、714源稳定。该结果直接确定失败的公开调用，不推定private内部返回分支，也不把本地RawHandle等同arena ObjectRef。

## 指纹补充与完整资源门

首次原20个构建/装配步骤完成，但Native13在system-mm处因旧Assembler源码fingerprint拒绝；原FAIL及无completed的事实保留，不称作栈超限。完整caller闭包复核确认选择器替换没有触及sort、heap、输入数量、element/key或递归下降。仅将原sort checker中该bin整文件hash重绑并加两行说明；反换可恢复原checker，算法AST与其它pin保持。原12项sort测试实跑通过，负控不改。

第二轮使用全新output-v2和Cargo target-v2；原工具禁止复用target，曾提出的复用计划在执行前撤回。原20calls/Native13完整通过，outer288.357194s，712编译输入与714审计输入稳定。最终714相比基底只有bin和proof checker两份不同；初次登记的一份diff是当时事实，完整补充见ignored证据根 `target/evidence/m1-20261018/ordinary-pm-caller-endpoint-domain-v1/` 的validation-addendum。

13个Native入口深度与上片逐项相同，原ROOT/LIMIT保持：SYSTEM/NORMAL Assembler117792/116976≤131072B，MM112256≤130800B，PM53824≤65264B。双Kernel各原54runtime roots、bootstrap及restore完整通过；runtime最大248432≤507904B，bootstrap64224/64064≤65536B，restore0。

16对实际ELF逐section比较：SYSTEM Assembler text减少36B，其它已列段相同；NORMAL Assembler已列段相同。Boot text减少12B、rodata增加16B，data相同；SYSTEM Kernel data尺寸相同、摘要改变，其它已列段相同。NOBITS只核尺寸。以上为静态证据，未测运行或独立HS峰值。

该调用点仅在target_os=scriptos编译。Host默认main不执行它，本片以实际Native binary和同v5 Guest红绿覆盖；没有新造source-text assert或替代fixture，也未机械重跑无关Host。旧Host/SourceCaller结果保留历史标签，不转写成本轮fresh执行。

## 同源 Guest 与当前边界

同源原strict SYSTEM9实际RC0、21events、九组canonical role/digest请求回复全同frame/sepc且PC+4，后继restore/finish完整，outer189.465578s；saved observer逐字等原版，GDB/QEMU0、非timeout、输入metadata exact及714源稳定。只签SYSTEM9。

相同v5 overlay的新诊断为830events/342pairs，逐对同frame/sepc/PC+4。121份MM公开action proof、9个Window Success、50次WouldBlock和SealLayout Success保持，LA334再次Success。Snapshot337的72B Buffer/deadline与Endpoint338精确联结；本次实际target为type1/slot6/gen1，Kernel返回Success与Assembler-local Invocation。随后descriptor Close成功，同Invocation的TakeResult48和Close均Success，已越过旧Endpoint StaleHandle。

Assembler随后以OperationDenied7/StageLaunchAuthority15退出。原v5未捕PM Receive/Reply或TakeResult payload，不能推定具体拒绝原因、PM admission、Acquire、StartCommit或ordinary执行；本轮selected PM calls为0。进入原stop时的辅助failure-frame读取报unaligned current frame，该原错误保留；退出前mapped role11的公开ExitDeclare已经完整记录。原执行器FAIL/GDB1/QEMU0、非timeout、输入metadata exact，inner301.895953s，714源保持。原失败不改签普通启动PASS，后继独立定位，不混本片。

有限完成由独立review按最终冻结候选精确CAS登记。PM StartCommit、ordinary精确身份/VU/typed业务Ready/argv、动态IPC/Device生产回收、物理Release/ACK与D90闭环、Assembler持久consume/typedClose、Unhealthy整代、第7/8、DYNAMIC父项及F2/M1仍按各自完整合同验收。
