# A3 2.3d.9：Audit 无父 Invocation 的 Start 恢复实现检查点

本片实现已通过 host 和原 Native 资源门，当前 producer22 严格首次 SYSTEM9 Ready 也通过。2.3d.9 保持 OPEN：本次两个有限诊断均没有捕获 Audit 的真实 Start WouldBlock → descriptor Close → Drain commit → Yield → 重新准入样本。

## 实现与停止边界

Audit 原 MM Acquire 与 Raw 调用沿每逻辑请求的同一绝对 deadline 和四次 attempt。仅无 Invocation、零 payload 的 canonical Start WouldBlock允许前三次重试；Raw 原 driver 先成功关闭 descriptor，才返回 StartRefused。第四次拒绝、其它 Start 状态、非 canonical 回复、Clock/Yield 或 descriptor Close 错误停止，不增加第五次或尾 Yield，已启动调用仍走原 Wait/Take/Close。

collecting callback 使用一个 request-local bool 识别原 MM/Raw endpoint 的拒绝；重试 Yield 消耗该标记，先在原未用 spool 尾部有限 Drain，再执行原 Yield。成功或其它 Start 清除标记，Pending 的后续 Yield 不沿用旧拒绝。Drain 复用原 WaitOne 路径，满尾在发调用前停止；已成功 copyout 的数量在后续错误时仍累计到 count。原 sealed prefix、2048 record spool、99条 batch、工作界、Seal/Ack 与 owner 范围保持原合同。

## 实际 host 与资源门

host40 的实际结果是 330 passed/1 failed：新增 ReadObjectRange fixture 错把原 Snapshot 长度128写成80。仅修正 fixture 后，host41 实际完整 services331/0/0。四组新增测试覆盖实际客户端四次拒绝、固定 request/end、descriptor Close 前置、Drain/错误/满尾、标记清除、无第五次或尾 Yield。mock Drain 不作 Native commit 证明。

producer21 原20个 build 调用/17产物成功，但 mandatory Audit sort 门因 whole-source fingerprint 变化拒绝，外层 RC1；保留实际失败。重新审查 select_prefix 的完整 name-binding closure 后，仅更新两个 whole-source pin：原656字节 record、u64 key、2048入口界及 Rust sort 算法/递归界未变。当前 checker 单独绑定，producer source634 不包含它，因此不虚构一次新 host run。

producer22 原20调用/17产物实际 RC0，mandatory Native13、kernel51、bootstrap、restore-prefix、HS原门通过。Audit21840/65264、Package126976/130800；bootstrap64272/65536、HS123552/131072、kernel最大236720/507904，restore-prefix0；同图仅 SIZE16 的 restore 负例拒绝。source634 与 host41 完全相同。独立 host1300、失败21/re-audit879及 Native22资源538固定输入三读通过；Native22原报告的 result 字符串残留 Native20 名字，实际 paths/source/artifacts 是22，原报告保留并明确该笔误。

Root 核实际 dep-info、includes、ELF、68个 public host库和原资源门后，分别清理失败21与成功22的 owned target，各1598317013字节/2713文件；保留实际产物、库、FW、日志与源码身份。source630成员复用已提交 F1，boot_invocation.rs 复用已提交 d8，三处 Audit 源随本片封存。

## 当前 producer22 的实际运行

未扩展的原 SYSTEM9 验证器首次运行实际 RC0，836.96712875秒，21事件包括九个根的 Ready request/reply、额外 restore 和 finish。停止盘100663296字节，SHA256 `50dfc67ba9af9dfe68ea0fdc6ddd33b97a694cf21e8572400f3a74c3b1a015a0`；receipt SHA256 `b03938fd582e6f2af12d51818696910af91e95cbd5f3c2b7f1fe2e8fc36a4b17`。原完整 parent validator 与12个父成员 before/after 均通过，独立 v72 核749固定公开输入、原事件/盘/parent合同及 source634。这仅接受本次严格首次 Ready 和完整父盘。

诊断 v1 从当前 producer22 的 fresh 原盘只读观察，901.199874791秒后原 driver 超时 RC124，最终八个根 Ready（含 Package），未捕获 Audit 拒绝/Drain/重新准入。结果 OPEN；原超时不能解释为某个启动故障。

诊断 v2 从上述真实停止盘副本启动，先执行原完整 parent validator，固定原 observer 及当前 producer22/source41 身份。356.628142667秒后在原 observer 的 entered ready_failed 停止，七个根 Ready，public failure frame 为 Package Ready 前失败；完整 inputs/parent 稳定，无 diagnostic_error。有限观察 OPEN，Audit Start/Drain/Yield目标样本均零。该扩展观察不代签原严格 current22 restart。

v2 保留实际 public frame、原寄存器、当前 ELF/内核 anchors、MI commands、所有输出及停止盘。失败 digest `a54361b88c84d7e145e428a5205b38541868043a5baa9cf2dcd6a8cdbf5fc2f0` 的 Heap/ResourceExhausted/64poll末尾状态沿原 failure preimage 单独核对；它不证明 Audit d9 因果、provider Pending、Close 成功或 backing rollback。Package 的内存生命周期由原 owner 独立处理。

## 未验收范围

本片不关闭 d9 的实际恢复、Invocation Wait/Take/Close、持续压力/维护净额度、严格 current22 restart、Package query 内存生命周期或完整 M1。诊断重试计数从所选首次 WB 后开始；spool 未用尾部与 sealed prefix 不相交由 host/source 合同核对，不能冒充独立 Native prefix before/after 观察。后续按真实阻断点推进，保留本次有限结果。

## 封存检查点

archive-v2实际RC0：[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-audit-start-drain-manifest.json) 1354705字节，SHA256 `abb4080700f5adaa078ca9fe8a4f0d21941610d439c9001b67f667526c359628`；842 regular/841 payload，压缩70543470字节分两片（41943040与28600430），解压tar711884800字节。重拼SHA、每成员size/mode/SHA、gzip EOF/CRC及原inputs/确切依赖after稳定通过，临时完整tar已删除。v1因parent metadata字段名不符在封存前停止，原runner/实际失败保留；产品验证器未修改。归档中的本说明是封存前版本，此结果后附。

Root完整physical读回独立v72的749与v73的742固定输入，均完整SHA/大小/mode且before/after稳定；分别确认严格first22/完整parent、最终v1 OPEN和实际v2 terminal/零恢复样本。报告235331字节/SHA256 `c3d2d917ec236b3672ebc32f78f37a038ba5e0597afba209de1bdc1158417c0b` 与233032字节/SHA256 `dd6aad2300b4f86108256de942f0b462878c0516798cb6764932ec6d8f2337fb`。v73为封存后报告，保持原档不重写。

独立v74实际只读核对通过：2203固定输入两遍稳定，两片重拼SHA、gzip EOF/CRC、842 regular/841 payload及其实际源、631复用加3新源的634闭包、四组依赖身份均核过；d9保持OPEN且无确认阻断项。report1180997字节，SHA256 `817fc6b11444d1456f9b0e95effb27e8a9eaaf6b732ffceef18c9cd438325040`；reader16752字节，SHA256 `4cbc9451aa5bed0e229c42a66ce37261d077bd798142c55abe566e028f9c264b`。Root完整physical读回2205输入稳定，报告743537字节，SHA256 `eb4ab7b1dbd02b88cfe07d62e877d0839f090ad21ad76bbc31e48f1ae50365a0`。独立reader两次准备错误（误要求说明的封存前/后版本完全相同、误猜复用字段）保留，最终门按实际prefix/后附关系与各自schema核对，不改既有归档或产品门。
