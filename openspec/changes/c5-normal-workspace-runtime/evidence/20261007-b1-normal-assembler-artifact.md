# B1 NORMAL Assembler 编译输入与完整局部制品

产品基线 `7cfab9d3d6567a5207e7c0f41afd3c0558b97192`；其后 `5a4c1eda269f0d46961b7eeab0f5a7a8daf4a7ca` 只提交三项后续审计拆分，没有改变构建输入。本片完成原 2.2/2.3 下的单项 Assembler producer 前置，复用原制品 owner、native preparation Entry、五初始 handles 和两 bulk windows。完整 NORMAL4、唯一 provisioning、两 kernel/source/handoff、runtime imports/Buffer、物理 freeze 和 guest 仍沿原开放任务验收。

## 同一早期输入与后置核对

`M1AssemblerRootBuildProfile` 是无授权的 pre-ELF 值：完整 checked RawStore 输入、SYSTEM/NORMAL 选择与明确的本地实际 role。SYSTEM role 必须等于原 SYSTEM Assembler boot binding；NORMAL role 来自本地 machine 输入，允许两 VM 的 role 数值相同。所选 caller row 必须已经具备准确九项 preparation operations（mask511）；构造器不扩大机器授权。NORMAL 没有 RawStore boot Receive binding。

同一 profile 生成源码供原 `scriptos-assembler` 编译。新的 readonly metadata 为 224B：`M1ASM001`、side、保留零、本地 role、原 200B RawStore metadata。包装器要求唯一精确符号、只读 `.rodata` 和唯一只读 PT_LOAD 的字节一致；旧 raw-only Assembler symbol 拒绝。SYSTEM Ready 委托原 v8 合同，NORMAL 以独立 v1 域绑定实际本地 role、SYSTEM providers 与本侧 raw domain/mask。原 C4 制品入口和其他 RawStore/Package metadata 门保持原合同。

后置源码核对从同一最终 topology 取 SYSTEM8/NORMAL3 实际 role 和完整 raw 输入，再严格重发比较。早期 emitter 不接收最终 kernel 或全机摘要。NORMAL artifact 固定 local index3/object15、Audit bit2；Package/Raw slots2/3 是批准的 SYSTEM peer imports（mask3/511），MM slot4 仍是本地 root1/v3。两窗保持 Ordinary、WriteTransferred、Package两页/Raw一页。artifact getter 重新核所有 intents/publications/bulk、context、Ready、依赖与 image object；这里没有 runtime handle mint 或 peer admission。

## 实际验证及输入身份

最终 source-v4 有669项，只有9个 Rust 文件和1个 linker 文件改变，其他659项与产品基线相同；工作树 owned 文件与其 bytes/SHA 一致。root-final-readback 核每次 runner 前置副本/SHA、原 Cargo JSON、输入 maps、输出文件和最终绑定。

| 原实际执行 | RC | 结果 |
|---|---:|---|
| packaging-host-v1 | 101 | 新测试误用 private 常量，未运行测试；原源码/日志保留 |
| packaging-host-v2 | 101 | 新 actual 测试误移出 ObjectSymbol，未运行测试；原源码/日志保留 |
| packaging-host-v3 | 0 | 179 passed / 17 ignored，原记录保留 |
| packaging-host-v4 | 0 | 179 passed / 17 ignored，最终 binary fresh=false |
| assembler-system-rv64-v4 | 0 | 原 JSON RV64/build-std/release 配方，fresh=false |
| assembler-normal-rv64 | 0 | 同配方、NORMAL 编译输入，fresh=false |
| paired-actual-host-v4 | 0 | 1 passed / 195 filtered；复用最终 packaging binary，fresh=true |
| shared-default-v4 | 0 | 无默认 feature，285 passed，fresh=false |

三项新非 ignored 测试分别核 NORMAL 完整局部语义、跨侧/metadata/import/window 漂移拒绝，以及两侧早期源码与最终 topology 对账。最终 v4 还修正旧 SYSTEM actual 用例遗漏的200B断言为新合同常量；普通179项 suite 未执行该旧 ignored 用例，也未执行其他16个 ignored 用例。新 paired actual 单独执行，不能将其称作旧 C4/SYSTEM actual 门或全部 ignored 验收。

最终 native SYSTEM/NORMAL 各128448B：

- SYSTEM SHA-256 `5b7327240ffb9f324b4b2226c3947ee9ba860972c049dd6d19df12067753d3ff`，实际 pre-ELF `paired-system.rs` 3384B/SHA `4a1c9953e0a2bfad9169b7bad91ca15ff30ac53bdc6dcc83205634c530151256`。
- NORMAL SHA-256 `ff414508cb503127372dea55c647d865e47d2575abeb5c83eb03d8a689d7981e`，实际 pre-ELF `normal.rs` 3385B/SHA `1982fd1fd22006cda41a1de1b82b9092d0eec4f8b3d734e3dbb512eea7e99b2b`。

这两个输入来自新 paired fixture：SYSTEM providers/raw roles77/83/19/41、NORMAL role53、NORMAL row domain30/mask511，属于显式合成输入。v3 full suite 的 `standalone-system.rs` 是不同 SYSTEM9 fixture（roles6/3/8/11、NORMAL mask1），只保留旧 emitter 输出身份，未用于两个 paired ELF；v4 不再写该共用输出。原 standalone SYSTEM artifact fixture 也不是该 SYSTEM9 输入，不互相替代。

新 actual 门用两个真实 ELF 构建完整 artifact、getter 回读，交叉 ELF 拒绝，核 metadata/PT_LOAD，并保留12项 plan/image/context/handles/provenance/facts。两侧 plan576B、image86016B、mapped393216B；NORMAL role53/workspace23/generation17/identity19/charge29/object15/deps4，SYSTEM role41/workspace1/generation1/identity1/charge1/object35/deps164。fixtures provenance 证明同输入内部一致，不代签唯一机器 provisioning。

## 保留边界

原 native Entry 仍执行 Head recover、catalog receipt/range、persist，再释放 preparation heap/Decommit/Release 后 Ready/idle；没有新增 ordinary NORMAL Head/ROAssembly/launch loop。本片未运行 guest，未调用 HS snapshot 或打开当前 kernel/materializer 的 local-only bulk admission。

三项审计债务分别沿2.3.3 complete-source bulk shape、2.3.4 NORMAL startup 下界、3.1.13 receiver-local peer Buffer/Invocation/custody/预算/Audit/terminal 闭合。通用 Ordinary profile 本身允许两种 canonical mode；业务 wrong-mode 拒绝必须来自原 role-specific 或 Assembler exact 合同，不能给通用 key 强加接口含义。所有 lower bound 和局部 mapped 数值均不代表9/4物理 freeze。原2.2/2.3/2.5、B3/B4/F1与M1保持开放。

## 交付与保全

独立 NoCargo review 接受本有限制品前置。最终 source/gate 绑定35项、actual ELF/产出字节65项均通过（这些是只读检查数，不是新产品测试数）；不独立重算 Ready/BLAKE3 或验签。冻结leaf37个文件/1011188 logical B，两轮54个path/kind/mode/bytes/SHA条目全等；Root复制前后与本项副本全等。freeze SHA-256 `7c22c9e49b138d829f6c5991daf7c0cd33cf37e4c30d34f8e15b276c8d425783`，actual-byte readback SHA `0b4c2ec890efb108f15a2eea2a52d713c5406881c53efc4feb8eaa83ee0c799d`。冻结review保留原字节；准确ignored范围以本记录为准：常规suite的17项包含新paired用例，该用例随后单独执行，其余16项本轮未执行。

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-normal-assembler-artifact.tar.xz) 为8970648B，SHA-256 `61c26e08103dbe3716aa776a7a9f656b061354ef74e2c36cc64584c1c0b62876`；4020个payload、2889个内容+mode内部hardlinks逐实际member核验，manifest SHA `aab7fa2ccbde03549f122b6a1db05fee2959e1fa8dcfd9799e6d343beca244fb`。输入五快照、实际binaries/ELFs/parts、执行前drivers/SHA/argv/env、原stdout/stderr与独立review均保留。

553份Cargo dep-info/fingerprint是清理前own target的联合快照，不是逐process include追踪；external registry/sysroot不宣称hermetic。原host smoke tests自行删除的临时编译源码未额外保留；本项generated paired inputs与实际Native artifacts明确保全。归档验证后仅删除own target984文件/431910069 logical B，没有evidence inode重合，payload前后全等；冻结payload不再修改，cleanup/提交回执在仓库外。此前已提交E9/E10/E11/E12 evidence副本经原manifest和committed archive精确核对后清理，外围回执保留。

OpenSpec strict在最终task摘要下通过；限定rustfmt和diff检查通过。完成的是2.2-normal-assembler-artifact，不扩大原M1开放项的接受范围。
