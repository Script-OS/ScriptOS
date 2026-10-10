# F1 ordinary SYSTEM 的共同 kernel/wire 身份

范围为 [tasks 2.2](../tasks.md) 的共同机制。基线为 `c36602de69411bf2f622e2e62c4bdcb9271a8d3d`；具体源码、fixture、实际 ELF、命令、退出码与 SHA 见 [receipt](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261005-f1-system-identity-receipt.json) 和 [日志及工件归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261005-f1-system-identity-logs.tar.gz)。2.1、完整 F1/B1、普通 MM Prepared 与 guest 仍开放。

## 提交边界

`ExecutionSubject::System { assembly: AssemblyRevision, package_instance: PackageInstanceId }` 复用既有 nonzero u64 身份。它表示普通执行主体，没有新增 ServiceId、UserId=0 或启动机制。机器批准的 scoped grant、持久 immutable Assembly/exact target producer 和实际 MM 的批准计划仍须由后续生产链交付。

- Assembler `StartPrepare` 在 Move、槽位及 budget 变动前核 System scope、descriptor assembly/instance 与 layout seal 的 exact 关系；普通 System 使用 `ServicePager`，不能进入 `BootWired`。初始全驻留不改变其普通 MM 对象性质。
- 原 `StartStageHandles` 和 Commit gate 共用。Commit 重验 authority subject/workspace、context、issuer assembly、layout seal/pager。内在 authority 的 deadline 使用 `now < deadline`；达到期限或这些绑定失效走原 terminal StartFailed。调用尝试的 request deadline 只拒绝该尝试，不能据此终止仍有效的 permit。terminal abort 后 draft budget 仍由 D90 finalize 结算，不提前退款。
- `SealedCaller`、formal runtime 分类、Receive、Fault、Audit 与 ordinary exit 消费同一 typed identity。Boot ledger/Ready/materializer 的专用入口继续拒绝 System。Fault 发布和后续 thread 绑定在修改前拒绝 System subject 与 common package instance 的别名。
- Mapping、D90/D130 与身份摘要包含 System 的 assembly/instance；System charge owner 的 subject instance 必须等于 common instance。这里核的是 canonical 表示，不能代替 MM/HiveBase 对完整 typed charge plan 的批准；共享 provider 的 charge owner 不要求等于当前执行者。

## 版本与真实输入

当前规范是 [Native ABI v11.1](../../../../docs/interfaces/kernel-abi/native-abi-v11.1.md)，数值 `KernelABIRevision=11`。Receive revision 3、Fault revision 2、AuditRecord revision 2 独立硬切；header/owner/record 仍为 192/40/656 bytes，Receive identity 仍为 56 bytes。System tag=2，身份与 Assembler issuer 的 assembly 一致，subject instance 与 common package instance 一致；未知 tag、旧 revision、System/BootServiceSet 配对及独立字段漂移拒绝。高位 u64 手写向量覆盖真实字段宽度，Audit 四份身份逐位置核对。复制 wire 不铸造 authority。

UserRecord/Membership schema 1 继续显式拒绝 System grantor/creator。未来普通 SYSTEM 创建用户或 membership 需要另定持久版本、授权与恢复合同，本片没有扩展创建权限。

InterfaceContract/PackageManifest 的独立 Python wire 向量重生成 ABI 11 bytes。ELF corpus 经已有 LLVM/Rust producer 真实重建，detached provenance 使用一次性测试 key 签名，私钥随后删除；没有修改旧 ELF note、补签旧记录或选择 attestation 自带的 trust。notes/content/closure 的说明和 hash 同步，内容构建记录见 [fixture rebuild](../../../../crates/packaging/tests/fixtures/native-provenance/rebuild-20261005.md)。

QEMU ordinary test catalog 经真实 package/provenance/deployment graph gate 重建，两个既有 action 与两节点 forest 不变；machine test roster 使用该次 builder pub 并按既有 key_id 升序排列，保留另一把 key 和 epoch 1。修改只同步 catalog binding 与普通测试 provenance 输入。`qemu-virt-m1-profile.rs` 的历史 ABI 10 root/profile 和 image/Ready digests没有手改；它们不能通过 ABI 11 exact gate，须由 B1 实际 producer 重建同代完整输入。旧 fixture 的 QEMU 结果也只保留为 ABI 10 历史。

## 验证

| 实际命令范围 | 结果 |
| --- | --- |
| shared，machine-generation/c4-memory-import/raw-store-format/package-format | 383 passed，exit 0 |
| kernel 默认 lib | 1037 passed，exit 0 |
| kernel c4-memory-import lib | 1133 passed，exit 0 |
| ordinary System kernel 专项 | 6 passed，exit 0；另有 charge digest 专项包含在全套 |
| system-services m1-boot/c4-memory-import 与 runtime-native lib | 273 + 35 passed，exit 0 |
| 完整 packaging（含 provenance、catalog、持久恢复及 compile-fail doctest） | 367 passed，12 ignored，0 failed，exit 0 |
| RV64 formal kernel、M1 PM/MM，pinned nightly/custom target/build-std | 实际 release ELF 构建成功，exit 0 |
| 同代实际 PM/MM ELF 的两项完整 root artifact producer 测试 | 2 passed，exit 0；实际签名为测试 policy 输入 |

kernel host 测试覆盖 Prepare→Move staging→Commit→sealed caller→普通 exit、Prepare 别名/BootWired/等时到期的无副作用拒绝、Commit 六类失效的 terminal abort、Fault publish/bind/dispatch、Audit 来源投影失败仍可重验且不消费 source。使用现有 host MM/layout fixture 和对象模型，未执行普通 VU entry、typed Ready 或 guest D90。

失败日志一并保留：旧 ABI golden 与 catalog/provenance 输入、测试 helper 名字/类型推断/错误退款断言、初次 formal link 缺少规定的 norelro 参数，以及 System fault 测试误用了固定 User owner 的 fixture helper。完整包装回归还发现两次实际内容构建期间 shared 源码并行变化：ELF 相同但 source snapshot 不同，原 same-source provenance 检查拒绝。随后冻结输入连续重建并按实际源码记录复验，未弱化原检查。最早 shared 探索命令的 shell wrapper 只返回了 tail 的 exit 0，没有捕获 cargo exit；其失败日志不作为 cargo 成功或精确退出码证据。

未运行整个 `verify-formal-abi.sh`、全部 root artifact/profile 的生产签名装配、machine image/lease、QEMU/guest、实际 NoEnvironment SYSTEM 服务、MM Prepared/资源上限和 deadline 验收。既有 formal stack/budget 债务未改阈值；这些产物不构成完整 ABI 11 machine boot 批准。

构建使用本片 `/tmp` Cargo target，incremental 关闭。完成后保存小 ELF 和日志，再按绝对路径、非 symlink、Cargo tag 与预期目录核验清理；共享 target、reviewer scratch 与历史证据保留。
