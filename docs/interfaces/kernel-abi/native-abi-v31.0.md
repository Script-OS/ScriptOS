# ScriptOS Native kernel ABI v31.0

Native revision31硬切；未改条款继承[v30.0](native-abi-v30.0.md)。Clock2、ProcessSelf5、Identity4及SDK/ELF notes使用同一版。当前签名Guest仍在验证冻结的ABI28启动主链；本版的Host/RV证据不能代替最终Guest验收。

## Identity admission与ServiceReference条件发行

Identity interface revision4、operation-set `0x534f534944450004`。原六项操作后增加Evaluate7和Consume8；二者通过原Endpoint调用，零inline、一个Borrow ServiceReference，ENTER=1、budget1、depth0、NoBulk。Evaluate descriptor为operation32B及NORMAL workspace/generation共六word；Consume只有operation32B四word，必须提交exact短descriptor。

Evaluate成功通过原Reply DelegateExact交付一个Admission1引用，interface为`[0x534f5341444d4954,1]`。80B公共facts依次为User、Credential、Credential generation、NORMAL workspace、generation32|ClockEpoch32、Identity revision、membership epoch、ENTER、session hard expiry、seat Process slot32|generation32。当前account/membership、真实seat/issuer、NORMAL pair及Clock在消费点复查。Admission持有期限沿真实session hard expiry，RPC deadline只限制本次执行。

原Endpoint Mint `0xffffff12`增加两word条件形式：

- `[source_service_reference, required_rights]`：在同一Kernel gate核真实source引用、grant、撤销和provider存活，再发行当前provider自己的引用。新引用期限由当前provider grant和业务校验约束，不把短Borrow/RPC期限当成业务持有期。
- `[pending_reply, caller_local_launch_authority]`：同gate重取真实Reply origin及原caller表中的User LaunchAuthority；普通User origin使用INVALID selector。mint facts前三word必须等于UserScope的User、workspace、generation32|ClockEpoch32，期限不得超过该真实scope。

两种形式都不以复制的facts、UserId或裸handle bytes授予权限。

## 受保护的User admission交付

ServiceReference operation3把Identity保留的真实Admission引用交给原protected NORMAL pair。Kernel先在原mailbox暂存不可见帧，撤销源引用后才发布；Busy保留原引用，调用者沿原operation/deadline重试。发行者Close最后的本地保留，不能再次Mint或消费同一operation。

HiveBase-private function10 stage、13 commit、11 receive、12 ACK复用原单mailbox。256B `SOSLWA01`帧绑定machine epoch、channel generation、单方向sequence、exact pair、export generation和原80B claims，不传输源Kernel裸handle。具体布局见[本机工作空间通道](local-workspace-channel-v1.0.md)。

ProcessSelf interface/opset revision5新增operation10 ImportUserAdmission。只有NORMAL Assembler初始ProcessSelf显式授bit5（`1<<5`），默认rights不扩展。Kernel验证实际Ready BootRoot Assembler、当前pair及期限，沿原Lifecycle表安装User LaunchAuthority后ACK。成功返回真实LA、User观察值及expiry；公共观察值不代替LA。

## Reply UserScope

Reply operation3 DescribeUserScope，Blocking，两inline word为caller-local LA selector及32B输出地址，无descriptor/attachment。输出为`[UserId, WorkspaceId, generation32|ClockEpoch32, expiresTicks]`。

Kernel只读取这个真实pending Reply的直接origin。BootRoot需要自己表中的真实User LA；普通User直接使用封印的User context，其持有期限取原Invocation observation grant，执行期限仍取原RPC deadline。LA的原generation/owner scope决定撤销与期限。该查询与后续Mint之间的观察不能代替上述同gate条件。
