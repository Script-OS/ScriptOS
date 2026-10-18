# Ordinary StartPrepare：SDK mode 与正式 ABI 对齐

基底为 `54e246804fd854b84a8e1e8eeef936112bccf604`，对应既有 F2 / 2.1y.3a 下的 `ORDINARY-START-PREPARE-MODE-01`。

## 改动

`TrapCall::start_prepare` 原来固定使用 `InvokeMode::Start`，而正式 Shared decoder 对 LA StartPrepare 要求 `Blocking`、0 inline words、1 attachment、有限 deadline 和 descriptor Buffer。SDK 的 `cap_invoke` 会先执行真实 `validate_round_trip`，因此合法 typed 输入也在本地返回 `InvalidDescriptor`，执行器尚未收到调用。

产品仅将该 mode 改为 `Blocking`。Shared/Kernel decoder、操作号、描述符、权限、deadline 校验和资源预算保持。另加一个30行/1151B回归，实际构造 typed StartPrepare，再经正式 Shared decoder 验证完整请求。删除该唯一测试块并逆改单值，可逐字恢复原整文件；其他713份源输入不变。

## 实际验证

证据根为 `target/evidence/m1-20261018/ordinary-start-prepare-mode-v1/`。

| 层 | 实际结果 |
|---|---|
| 同一 exact SDK 回归 | 原 mode 为 0P/1F/23 filtered，失败原因为 constructor 的 `InvalidDescriptor`；改单值后 1P/0F/23 filtered。两次实际源、binary/.d、request/receipt/log均保留。 |
| 完整 SDK default / C4 | 24P / 80P，均0F/0I/0 filtered；原23/79项方法全部保留，只新增上述回归。原 bin 和 doctest 目标仍执行。 |
| 完整受影响 services lib | c4-memory-import + package-verification，460P/0F/0I/0 filtered，方法集与上一片完整460精确相同。 |
| fresh 原 producer | 20 calls 与 Native13 全部通过，712编译输入/714审计输入稳定。原15次Native proof执行全部RC0。 |
| Native13 静态深度 | 13项与上一片相同；SYSTEM/NORMAL Assembler为117792/116976B，原上限均131072B。未改sort证明或任何预算。 |
| 双 Kernel 原完整 linked block | 各54个runtime roots、bootstrap与restore通过；runtime最大248432B≤507904B，bootstrap64224/64064B≤65536B，restore0。 |
| 原 strict SYSTEM9 | RC0，九组canonical Ready请求/回复及后继restore/finish齐全，21 events；原执行器185.997103s，outer187.156349s，输入稳定。 |

实际比较同批16对公开ELF：SYSTEM Assembler text减少2B；Boot aggregate text减少36B、rodata减少16B；双Kernel data尺寸不变但摘要改变。其余已列text/rodata/data/bss的尺寸与可hash内容相同；NOBITS仅比较尺寸。这些是静态数据，不代表运行峰值或独立HS峰值。

未机械重跑无关Shared/PM/packaging或完整SourceCaller，也没有把旧执行结果改写为本片fresh结果。外部Source/raw/私钥未由agent读取或hash；原producer/verifier仍执行完整provenance、私有run.raw复制和QEMU消费。

## Guest 后续与验收边界

同源只读 diagnostic-v3 保留原 FAIL/GDB1/QEMU0、非timeout、inputs stable，原执行器229.068223s；813 events/334组call-reply，全部同frame/sepc且返回PC+4。观测只使用公开frame和原MM Snapshot固定selector，无私有Rust布局或外部Source/raw读取，不产生启动PASS。

原9个Window Success、50次WouldBlock重放及SealLayout Success保持，无旧Cancel。seq333为Assembler的160B descriptor Snapshot Success；紧接seq334实际发出LaunchAuthority(type17)、op1、Blocking、0 inline、1 attachment的请求，deadline与seq333相同，descriptor严格等于该Snapshot返回的Buffer。Kernel实际回复为规范`[OperationDenied7,0,0,0]`；随后mapped role11以`ProcessExitDeclare(status7, StageAssembly14)`退出，进入原stop。

这证明SDK本地`InvalidDescriptor11`边界已跨过，只签规范请求实际到达Kernel并得到拒绝。它不证明Kernel已接受descriptor/owner、实际StartPrepare成功或PMStart。`OperationDenied7`作为独立后继继续定位，不混入本SDK单值改动。有限child的完成由独立review按最终冻结候选精确CAS登记，不关闭F2或M1。

空 argv 与签名 consumer 要求 `argc=1` / `native-content` 的缺口另列；精确 ordinary 身份、实际VU、业务typed Ready、PM/Assembler完整Completion/ACK/Close、父7/8、Device/Unhealthy及M1继续开放。
