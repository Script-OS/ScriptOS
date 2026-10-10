# 原启动 descriptor OwnCall 完整性（2026-10-06）

## 交付

当前唯一 Native ABI 为 12。沿原共享 parser，`StartPrepare` 和 `StartStageHandles` 在解析 canonical descriptor 后、首个启动状态 mutation 前拒绝 `delegation_parent`，返回 `InvalidDescriptor`。生产修改只有两个三行 guard；未另造 CallContext、Reply owner 或授权分支。既有 OwnCall 限制按 v12.0 继承 v9.1，不为禁止输入另升 ABI。

核对原五处生产 consumer：InvokeStart 继续认证真实 parent，Reply result 和 MM exact result 原本已拒绝 parent；本项修余下两个启动入口。ABI12 新增的第六处 target-self op3 已在原 [F1 4.1](../../c5-native-application-launch/evidence/20261006-f1-process-self.md)独立拒绝委托 context。共享 Buffer/shape reader、GrantRestriction、identity、scope、预算与启动事务均保持原职责。

## 回归

同一真实 descriptor/launch route 分别拒绝不存在的 Reply raw、真实安装的 Reply、实际关闭后同 raw 的 stale generation。Reply 来自真实 InvocationAuthority create/binding/revocation/retain 和 ReplyArena create，安装在启动请求使用的同一张本地表；可用 delegation grant、binding 和 Invocation reference count 均读回检查。这是 owner 层的 host fixture，identity/Endpoint/policy 仍由 fixture 提供；它不代替 InvokeStart/Receive 集成。

Prepare 拒绝保留源表 snapshot、AS sealed generation/seal digest、空 Process/Permit 槽与 authority draft/budget。Stage 在先前真实 Self+Move+Delegate staging 后拒绝，保留两表 snapshot、完整 grant digest、Prepared permit/coordinator pin、Move escrow、Delegate grant、预算及外部 retain/release；不消费 Reply/Invocation，也不触发 terminal abort。随后合法 OwnCall 可 Stage 第四槽并 Commit，原 route Close/Abort 与完整 D90 回归继续通过。现有真实跨 provider IPC 委托链控制独立通过。

| 最终命令 | 结果 |
|---|---|
| sos-kernel 全量 lib，locked/offline | RC0；1046 passed，0 failed/ignored |
| sos-kernel 全量 lib，formal-c3+c4-memory-import，locked/offline | RC0；1144 passed，0 failed/ignored |
| 实际 RISC-V kernel release binary，原 linker 与 panic=abort | RC0；ELF64/EXEC/RISC-V，含生产 common dispatcher 符号 |
| 格式、OpenSpec strict、引用与 diff | RC0 |

两次全量调用合计 2190 次通过执行，存在跨配置重叠，未作唯一测试计数。局部最终 route 5/5、IPC control 1/1 的原日志另保全。完整正式 `verify-formal-abi.sh` 本项未重跑；原 ABI12 正式门仍因 PID 808/800、裸地址 624/610 返回 RC1，不能把本片 binary cross 写成该门通过。获批准 Assembly、Namespace、普通 MM Prepared、正式普通 assembler/PM consumer、C5/C7、登录、shell、`/app`、`/deps` 与 guest 保持开放。

## 输入、失败尝试与工件

491 个 tracked 构建输入在最终两组 host 和实际 binary 构建前后 SHA/长度相同；最终 lifecycle source SHA-256 为 `0ac064f012014470bd368d55706ae0798463b6c93959a4585f87e52a2c03b968`。实际 kernel 为 1433464 字节，SHA-256 `5f21b880b8d781610b5e60cd15320af42530d09f02859bab10aa9ae0dc1de1b6`。九份最终源码/合同副本、实际 ELF 与完整命令/环境/RC/日志均保全。

十四轮局部尝试包括一次错误 exact filter 的零匹配（不计验收），owner helper 的 import/tuple 与 usize 编译错误、Reply 安装后 snapshot 时点、Delegate depth 和累计 staged count 的 fixture 断言修正。未放宽产品检查；全部失败日志和真实调用记录保留。最后完整 host 与 binary 使用冻结源及同一稳定 cargo/rustc/rustdoc；无 QEMU/签名 raw 或 guest 执行。

## 清理与归档

实际 ELF 保全后，只删除本任务专属 Cargo target：703 个文件、633712192 逻辑字节；收据确认路径消失，共享 target 未动，磁盘约 55 GiB 可用。

[完整证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/start-descriptor-own-call-integrity/evidence/20261006-start-own-call.tar.xz)为 1259120 字节，SHA-256 `1ea9023a5d1bbc96703d3068f7a86723d7a55a310d049688928111823db0d90f`；63 个文件成员的 manifest 已逐项读回核对长度和 SHA。13 份最终 source/contract/document 副本与工作树相同，实际 ELF 和完整失败/成功日志均在包内。
