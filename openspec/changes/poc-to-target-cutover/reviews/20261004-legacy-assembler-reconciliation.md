# 保留装配器增量效应与传递撤出逐项审计（2026-10-04）

本轮核旧F1/D39/D40的reconcile、替换、L-Raise、remove与冷装配对照，共20项。确认两项限定P2：**替换包时旧provider注册失去撤销记录而遗留**、**移除provider仅停用直接依赖者，传递consumer仍active并绑定已注销目标**。分别立[旧效应撤销项目](../../legacy-assembler-replacement-effect-teardown/proposal.md)和[传递撤出项目](../../legacy-assembler-transitive-withdrawal/proposal.md)，各4项未实施任务；未修改产品实现。

这两项在有效、有界、单realm的旧图上由原函数摘录观察确认。原固定F1的G2使用相同p键，G3只有一层依赖，没有在本轮执行或观察其失败；NORMAL不运行F1/reconcile，formal assembler仍走独立preparation。**不据此宣称当前普通应用实际启动失败或运行期`/app`、`/deps`可用。**D39/D42的平面键已由D71取代，两个项目只承接保留核心；C7若直接删除，可用删除及替代consumer证据关闭。

## 输入、执行与原代码边界

冻结HEAD `7c8abcc76ee1e1e32b286ede71d9f01697fe66d1`。33核心输入中9项源码/构建输入均与HEAD相同；12份未跟踪C5设计，5份tracked文档含其他聊天编辑。前8条命令在执行前后守卫全部33输入和6个adapter，无SHA漂移。确认观察后建立两个提案，另采8文档；仅命令9–11及出版核对41输入，未把补采提案算作第一次编译的输入。

Rust 1.98.1 Apple host standalone编译一次。选取原assembler六个函数体（reconcile、re_attach、load_pkg、l_raise、remove_entry、provider_name_of）和原IPC-REG两个handler，逐字保留；同时保留原表声明、asm_protocol及必要常量，共20份带源SHA/物理行号的摘录。这不是两个完整模块或sos-services crate编译。dep-info仅4个本地fixture Rust文件，不包含原模块路径，原完整输入及摘录对应由独立SHA记录证明。

表内A指`crates/sos-services/src/bin/service_assembler.rs`，REG指相邻`service_ipc_reg.rs`；lib为`crates/sos-services/src/lib.rs`。行号来自冻结物理源。

store/HPA/固定VA/IPC/Message/reply/console是受控fixture。store保存合法旧格式字节，checkout只拷入本轮独占、168-byte有效宿主backing；BLOCK_VA的offset表达式由adapter换算到该backing。原函数体不改，未映射或解引用实际HPA/guest地址。registry表与register/dereg函数体来自原源码，发送方固定原ASM_PID，查找返回owned值；没有普通trap、launch或共享RECV借用执行。

六条exact观察各1 passed/5 filtered，0 failed/ignored。三条断言现有缺陷、三条为同p键/直接撤出/叶子撤出控制；不能把缺陷断言作为修复PASS。原模块既有tests=0；总11命令（版本、编译、六观察、三strict）RC0。没有Cargo/RV64/QEMU、真实IPC/store、普通启动、进程stop或formal all-hart drain执行。

## 按 task/spec 核对

| ID | 原条款与接缝 | 当前实现、判断与验收边界 |
|---|---|---|
| LR01 | retained F1与NORMAL/formal消费者分层；A:202–205/213–281/315–354 | rust_main的quiet分支进入normal loop且不返回；F1五图仅VERIFY调用reconcile。NORMAL只准备launch内容并进cascade；formal Entry独立prepare/Ready/Sleep。不能把旧核心观察当C5 ordinary launch。 |
| LR02 | 原有界数据模型；lib asm_protocol、A:81–139 | MAX_ENTRIES=4/MAX_KEYS=4，图168B、包80B、单REALM_DEFAULT。有效fixture最多三条目，未测非法图、跨realm、全registry容量或普通AssemblyRevision。 |
| LR03 | D39/D42历史边界与D40效应规则；decisions index:50–51 | D71取代平面键/realm语义；D40仍表达效应可撤销、consumer先撤与同图冷启动收敛。本轮限定保留实现的机制债务，不将旧键接口重新立为长期架构。 |
| LR04 | 新图先快照再嵌套checkout；A:708–735 | 原reconcile核长度、magic/count，再把name/revision拷到局部数组；随后package checkout覆盖scratch不影响这些值。host用合法图字节走实际摘录，未运行realm/重复name/恶意输入拒绝。 |
| LR05 | 相同revision跳过，失败不自动重试；A:756–759 | failed replacement后再reconcile同图，仅增加一次图checkout，没有再次取包或注册；该控制保留原L-Raise历史语义，不把缺失provider的自动重试加进修复。 |
| LR06 | **P2：替换前旧注册必须仍有撤销记录**；A:763–765/912–917 | 原load_pkg清reg/p_keys之前未注销旧键。合法A-key旧包→B-key新包后，新entry active/reg正确，但registry仍含A、B；同图冷装配只含B。由旧效应项目承接。 |
| LR07 | L-Raise不能只回滚新表就声称旧效应恢复；A:953–970 | 新B-key注册后因missing依赖失败，原l_raise注销B但旧A仍留；随后空图remove也只见新表，A仍存在。冷装配失败图活跃键为空。此为LR06同一缺陷的失败/最终移除证据，不重复立项。 |
| LR08 | 原G2同p键行为的限定控制；A:226–245、REG:382–393 | registry重复注册覆盖同名并返回Success；保持同p键的旧→新包，增量与冷装配均只有一个键。这解释固定G2不能覆盖p集合变化，不宣称原guest G2重跑通过。 |
| LR09 | 完整package/content检查与 effect时序；A:897–948 | 原load_pkg核包长/magic、d/p上限，并检查CODE_MAGIC内容可达；host采用该流程。fixture revision为受控键，不执行service-store内容寻址/BLAKE3认证；读到合法描述符不证明旧effects已撤销。 |
| LR10 | **P2：受影响依赖闭包必须停止提供**；A:974–1011 | A→B→C中移除A，B inactive且解绑/注销，C仍active、bind used/provider=B且继续注册C；lookup B已NotFound。原reconcile按相同revision跳过B/C，冷装配余图则无活跃provider键。独立传递撤出项目承接。 |
| LR11 | 直接consumer先撤控制；A:980–1011 | A→B移除A时B inactive、原binding不used、B reg false，两键均注销；六观察中该控制通过，限制问题在传递闭包而非所有撤出都无效。 |
| LR12 | 叶子移除与无关条目；A:1013–1021 | A→B及独立C图只移除B，A/C仍active、键集合A/C保持。未来闭包修复不得全表停用或重装无关条目。本轮没有环/共享consumer执行，其有界终止/幂等需实施复验。 |
| LR13 | 图内provider名字来自当前有限表；A:1133–1144 | provider_name_of复用调用方entries，避免在活&mut期间重借静态；host确实派生链上provider名字。不能把pid相同当同一条目，亦未测试外部进程provider边/withdraw通知。 |
| LR14 | 旧registry效应和独立IPC合同；REG:371–446 | 实际handler摘录保留同名覆盖和按name/kind注销；reply/Message为host接缝。未测caller授权、reply-loss、provider死亡、真实进程registry清理；不把这种观察当typed capability授权证明。 |
| LR15 | 原convergence_check只是固定F1终态检验；A:1030–1126 | 原checker核当前entries/registry并固定dead/cli/stor键，不是通用冷装配oracle。本轮静态核该函数且不执行它；对照直接重置运行表后用原reconcile同图冷装配，比较活跃键，不虚称全部字段/历史记录相等。 |
| LR16 | IPC请求借用债务保持独立 | assembler launch/recv同槽借用已由legacy-assembler-request-borrow-lifetime承接，当前4任务未勾。本轮不执行handler-launch/cascade/recv_reply，无无效引用、trap或内存破坏观察；不把该缺陷混进两个算法修复。 |
| LR17 | 冷装配对照范围 | 相同descriptor/graph、同上限及原registry函数，reset仅清宿主运行表并保留store字节；成功替换2键对1键、失败1键对0键、传递撤出1键对0键。inactive与cold-failed历史状态本就不同，结论只需活跃键/绑定有效性差异。 |
| LR18 | C5 F/E/B真实consumer仍独立交付 | 三份C5 change的tasks是design handoff，普通loader/launch/MM seal/Namespace/File consumer尚在implementation-plan。原静态/app/deps及旧F1键不代签M1；正式源已按冻结字节核实际Entry，不重复新增已有运行缺口项目。 |
| LR19 | 精确计数和输入时序 | 33 core前8命令、8 supplemental后3strict/出版；8函数体/20摘录/4 fixture Rust依赖；1build/6新观察/3strict，0原tests/Cargo/QEMU。完整core、补采字节、原输出与Luna五输入SHA均归档。 |
| LR20 | 出口与整体审计 | 两个新项目各4未实施任务；优先由保留路径最小修复或C7删除实证关闭，不扩大为旧POC生产化。当前启动profile P1、C5/C6/C7用户闭环沿原项目，整体OS审计保持开放。 |

## 发布与保全

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-assembler-reconciliation-20261004/manifest.json)包含完整33 core/8 supplemental、20份摘录出处、fixture/source/binary/dep-info、11命令原输出、Luna当前机械清单及Atlas定位输出。Atlas的旧行号和同名函数跨crate误连只作定位，物理行号按冻结原源码；空search不能证明函数不存在。

本轮没有Cargo cache。二进制及dep-info先写ZIP并回读核SHA，再只清scratch重复编译产物，源码/日志保留，其他agent目录不动。提交仅报告、两个提案、证据与两处精确导航；原实现、task/spec/架构正文及其它工作字节保持。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-assembler-reconciliation-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-assembler-reconciliation-20261004/verify.py --current
```

verifier只读归档，不执行其代码或binary；current只报告字节漂移，不产生新启动/测试事实。

## 后续修复跟踪（2026-10-04）

[legacy-assembler-transitive-withdrawal](../../legacy-assembler-transitive-withdrawal/proposal.md) 已按原四槽表实现传递撤出。其[证据](../../legacy-assembler-transitive-withdrawal/evidence.md)包含五项宿主测试、RV64 service-assembler 构建和 guest 启动限制。上文仍是原审计时点记录；旧效应替换项目在传递撤出提交时独立保持开放。

[legacy-assembler-replacement-effect-teardown](../../legacy-assembler-replacement-effect-teardown/proposal.md) 随后完成替换前旧注册撤销和 L-Raise 部分绑定清理，见[验证记录](../../legacy-assembler-replacement-effect-teardown/evidence.md)。替换提供键时的下游依赖者失效、以及跨条目重名提供键的注册 owner 歧义，仍是独立待审债务；本项未将其并入旧效应撤销。
