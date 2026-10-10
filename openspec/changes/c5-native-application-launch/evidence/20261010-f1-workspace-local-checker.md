# F1 2.1.2l：本地声明的共用重建入口

## 完成范围

`WorkspaceSelectionProjection::with_checked_local` 将原 SOSWSEL2 的本地声明送入现有 graph/code/forest、完整 Namespace、NativeCapabilityBindings 和 NativeDeploymentBindings 联合 checker。入口核对完整 owner policy，拒绝 remote witnesses；非空声明使用原 owner，空声明保留 SOSWSEL2 显式 owner、使用零 occupied workspace rows。最终仍由原 `check_workspace_selection` 逐字核对原输入，成功后才进入 callback。

原 SOSNSEL2 的 `with_checked` 与本地入口共用私有实现。没有新增 wire、authority owner、ABI、quota 或排序边界。原机器 sole-SYSTEM fixture producer 从已经独立建立的完整单实例组合导出 SOSWSEL2，再通过此入口重建实际 source。

此入口只证明所给本地声明的一致性。SOSWSEL2 不携带全部 incoming reverse clients；没有 remote 行或 aggregate 相等均不能证明参与者覆盖。完整 2.1.2、独立完整 composition、publication/current trust/admission、Assembly/LaunchAuthority、实际 Native assembler 重建消费者、MM Prepared 和 ordinary Start 保持开放。本轮没有执行 QEMU/GDB，不提供当前代首次或重启验收。

## 检查结果

| 原执行 | 结果 |
| --- | --- |
| 旧实现上的新增 API 调用 | Cargo RC101，4 个 E0599；没有进入 runtime test，属于功能缺失控制 |
| 首次完整 Host | 321 passed / 1 failed / 22 ignored；新测试误设 provider 数量为 1，原 fixture 实际有 2 个接收槽 |
| 最终完整 common core + packaging Host | **432 passed / 0 failed / 26 ignored**，37 suites、36 个实际执行二进制 |
| 原 Native producer44 | RC1；system-audit 的排序证明按设计拒绝已改变的源码整模块 fingerprint，并非测得 Stack/SP 超限 |
| 排序边界源码重审与原测试 | 原/current 完整源码核对；仅更新一个 module SHA，原 10 项测试通过 |
| 原 Native producer45 | **RC0**，207.474 秒；637 份输入稳定，20 calls / 17 artifacts |
| producer45 原 Native Stack/SP 门 | **13 roots / 15 executions 全部通过**；188 个固定输入、139 个输出，SYSTEM9/NORMAL4 原预算 |
| producer45 原 HS 门 | **123552 / 131072 bytes**；原 13 项合同测试、56 个负向控制通过 |

Host 覆盖 SYSTEM/User 的原 Action/load-plan、空 owner、完整 owner 四个字段维度、缺失或不一致 Namespace、remote 拒绝、多接收槽及多个 reverse clients、未被引用的 provider 保留、伪造 final 拒绝。provider aggregate 由原联合 checker 重算，伪造 final 在 callback 前拒绝。

producer44 的 15 个 Native input ELF 与 producer43 完整逐字节相等。producer45 的两份 kernel ELF 与原 producer41 证明输入完整相等，因此只复用原 kernel51/bootstrap/restore-prefix 证明；不是新执行。producer45 的完整 HS ELF 与 producer43 不同，已对当前 ELF 重新执行原 HS 门和合同测试。旧组合回执里的 HS/Native13 不用于当前代验收。

## 失败历史与输入保留

每次执行使用独立 output/runner；旧失败、源码快照、stdout/stderr 和 receipt 均保留。最初 Host 包装脚本碰到已经存在的 source71 目录，未启动 Cargo；metadata reader 的属性错误和不存在的 runner 调用也未启动测试。首次 provider 数量断言失败后，修正测试并用新版本执行最终全套。

排序证明先保留 producer44 的旧 checker，完整审查新入口/private factoring 未新增 sort、递归或 Package 排序输入边界，再把整模块 SHA 从 `1a37a32ccd9d56a8e351dec957f83ca08c2589c5540f06e3d201bd3e2de2996b` 更新为 `021570240860d6c2bf43e30ee9207abcc333f38e571526d318bfcbf143c61b4a`。所有 recursion bounds、原预算和 drift 拒绝门不变。Luna 第一次 inventory 误读旧 E guard/test，已保留该版本；v2 双读实际 R 文件并纠正，Root 完整读取。review agent 独立核对了入口、fixture 和排序调用边界。

最终 Host 实际执行二进制、104 个 compiler artifacts、265 项 metadata 已保留。Native44 保留 68 个实际 Host dependencies、668 项 debug/scriptos metadata 和全部产物；其失败 target 的 riscv64 HS metadata 未额外保留，不声称该失败尝试 metadata 全覆盖。Native45 的实际证明依赖与三类 target metadata 已保留。三个 Root 自有 target 共清理 **3940504065 bytes**；被保护证据完整字节和 mode 核对稳定。未清理 reviewer 或其他人的文件。

## 可复核入口

- [完整清单和原执行信息](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-workspace-local-checker-manifest.json)：每项完整 size/SHA/mode、实际命令/RC、固定输入到 retained payload 的绑定、历史失败和清理事实。
- 同名 `.tar.gz.part-*` 是新增公开证据，按序拼接；清单同时引用已完整核验的 7 份既有归档。所有 member payload、mode、精确 member set、gzip CRC/EOF、tar 尾部均核验。
- factory raw 仅记录事实，不收入 payload；本轮没有运行 guest，不把生成盘称为停止盘。
- 源码参考：[local checker](../../../../crates/package-native-core/src/native_selection_import.rs)、[原 fixture consumer](../../../../crates/packaging/src/boot_native_source.rs)、[排序证明 owner](../../../../crates/boot/formal-native-sort-bounds.py)。

只勾选有限 2.1.2l；父项仍开放。
