# Ordinary LA：intrinsic handle 不走 generic grant 域

基底为 `77d1c7a877608e25ec3cc2dad28ba4f08c808b4e`，对应既有 F2 / 2.1y.3a 的 `ORDINARY-LA-INTRINSIC-GRANT-DOMAIN-01`。

## 合同与改动

真实 NarrowSystem 经 `derive_system_launch_authority_for_process` 将 child LA 安装到原 Assembler 表。原 `install_kernel_handle` 明确生成中性 grant：NONE、deadline0/0、budget0、depth0、revocation0/0；操作授权由内核 typed/meta 层负责。

原 `preflight_ordinary_start_prepare_call` 在完成 typed creator 认证和 exact lease identity join 后，又对这个中性 grant 执行 generic `permits`，要求其撤销域等于 child 对象的非零域。这必然被判为 Revoked，再映射为 OperationDenied7。该 handle 的 deadline0/0 也不属于普通 grant 的时间授权通道。

生产只删除这一重复 resolve / generic permits 的四行335B。原 AS-owned/nonclosing、11words解析、actual local LA resolve/nonborrow、Occupied scope、issuer/workspace/deadline/epoch/parent撤销和charge、完整 identity==lease、creator custody 及外层 current-MM/physical joint 保留。没有改变中性 mint、generic Grant 规则、其它 Narrow 父 grant、权限、ABI、表或预算。

## 原诊断与真实回归

证据根为 `target/evidence/m1-20261018/ordinary-la-intrinsic-grant-domain-v1/`。前片函数命中诊断另保留在 `ordinary-la-start-denied-v1/`：原 FAIL/GDB1/QEMU0、820events/334pairs。仅 seq334 内的 dispatch、rebind、call-preflight、creator、charge 五个实际入口命中，随后规范回复7、探针禁用、StageAssembly14退出。入口不代表检查返回成功；这份旧诊断未读取私有 Rust 参数或 Result，不代签唯一内部原因。

本片扩展已有真实 fixture 的两个接点，净增25行1721B：真实 child派生→MC seal→MM Reply pair Move 后、原 StartPrepare 前加入 production preflight；既有真实 revoke 分支在原 early return 前重进同 preflight。没有复制 fixture、增加 enum/callback、手工签发替代 grant 或恢复撤销状态。原方法/ignored/后续 StartPrepare、StartCommit、回收断言保留，不能称旧 helper 代码逐字未变。

初步 red-v1 的16行版本独立保留。最终测试字节在 red-v2 和 green-v1 完全相同：同 exact 既有 Started 方法，实际红0P/1F、绿1P/0F，均1587filtered。红先通过错 MM owner→OperationDenied、错 launch→StalePermit，合法 case 才以 OperationDenied 对 Ok 失败；删四行后原完整方法通过。两次实际源、binary/.d、request/receipt/log均保留。

完整 formal-m1 实际1583P/0F/5原I/0filtered，1588行 Counter 与上一片原 formal 精确相同，包含 ignored reason、should-panic标签和执行多重度。真实 revoke 后的原 AS-owned/nonclosing lease 在同 preflight 被 StaleHandle 拒绝，原表不变；原 fresh-Move 拒绝与 Prepared target 断言仍执行。该负控限于这个真实接点。

## Fresh 产物与资源门

原 producer 的20calls与Native13全部通过，712编译输入/714审计输入稳定。13个Native入口静态调用深度与上一片相同，原预算保持。双Kernel各原54runtime roots、bootstrap和restore通过：runtime最大248432≤507904B，bootstrap64224/64064≤65536B，restore0。

实际16对ELF中，双Kernel text各减少128B，其他已列rodata/data/bss尺寸和可hash内容相同；Boot aggregate text/rodata尺寸相同但摘要改变，其它已列段相同。NOBITS仅核尺寸。这是静态证据，不是运行峰值或独立HS峰值实测。

layout叶只在c4编译。Review曾提出default Kernel补充门，随后依据实际cfg在执行前撤回；本片不执行或声明该门通过，也不机械重跑无关SDK/services/packaging。完整 SourceCaller 使用本次fresh产物，Source仅由原Rust测试内部消费，agent对opaque只核stat。

## 当前边界

完整fresh SourceCaller实际1609P/0F/5原I/0filtered，1614行方法/status/ignored reason/should-panic标签/执行多重度与原完整门逐项相同；原测试705.51s、outer726.459738s。714源、原22份公开输入重映射及2份opaque stat前后稳定，actual binary/.d/log保留。长测原样执行，无过滤或更改oracle。

同源原strict SYSTEM9实际RC0，九组canonical Ready与后继restore/finish齐全、21events，outer188.005068s，输入和714源稳定，原observer未改。只签SYSTEM9。

同源原v3只读诊断保留FAIL/GDB1/QEMU0、非timeout、inputs stable，原执行器210.055669s；815events/335组call-reply全部同frame/sepc且返回PC+4。原9个Window Success、50次WouldBlock重放与SealLayout Success保持，无旧Cancel。seq333的160B Snapshot返回Buffer被seq334规范LA StartPrepare精确引用，deadline相同；本次Kernel实际Success，返回类型正确的Process与StartPermit，已跨过原OperationDenied7。只签真实Kernel StartPrepare成功，不推定这些本地RawHandle等于Kernel ObjectRef或普通进程已运行。

seq335随后72B Snapshot亦Success，再见mapped role11以ProcessExitDeclare(status=StaleHandle3, StageAssembly14)退出并进入原stop。v3未捕获Assembler StartPermit staging细节，不能据此把StaleHandle归给某一个未观测调用。后继拒绝独立定位，不混本片；原失败不改成普通启动PASS。PMStart、ordinary身份/VU、业务Ready及F2/M1继续开放。有限child完成由独立review按最终冻结候选精确CAS登记。

argv、active IPC caller/bulk/provider责任、Device/真实HS transport、Assembler持久consume/typedClose、Unhealthy整代尾、DYNAMIC Completion、第7/8及M1继续开放。有限完成仍由独立review按最终候选精确CAS收口。
