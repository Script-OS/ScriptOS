# 实际Native代码成员与realm边界

> 2026-09-09，4.2；按用户授权采用推荐方案，取舍记入临时§101。
> 这是realm/initial CAP/NativeLoadPlan联合接线的前置，不是运行准入或完整LoadPlan。

## 先区分声明图和实际成员

既有DependencyBindings检查整份包和全部Content/Service选择，dependency_projection保留
完整声明依赖图。不能把它的每个节点都当成同一进程的代码：Resource只供读取，Service
provider是另一个进程；每个Executable也只使用其content_requirements/service_requirements
位集选中的声明。加载全部variant或全部声明会越过已经选定的执行边界。

本次明确进程内成员键为`(package node, executable index)`。package node是原装配输入中的
引用节点，executable是它的manifest条目；两者均不直接成为runtime identity。同一对被
多个slot引用时只产生一个成员，但所有slot/export边保留；同node的两个不同variant产生
两个成员，不因object/hash相等合并。两个不同node即使self与object完全相同也保持不同，
不能由loader自行折叠原来明确分开的共享拓扑。

这决定每个进程闭包内GOT/relocation/layout的成员关系，不创建新的realm。RuntimeCode
成员使用宿主ExecutionSubject、initial CAP、namespace/safe及故障域。原node若同时作为
Service provider部署，那份独立进程的realm、state或grants不能注入宿主。需要隔离的代码
仍使用Service边，不能用另一个variant名称代替进程隔离。

## 从同一checked图派生

native_code_closure接收root node、entry index和executable index。root必须存在相应entry，
所选executable属于entry variants、为NativeElf且具有Entry role；全量self/profile/provenance
已由原DependencyBindings检查，不提供另一个raw object/provider输入表。

从root成员开始BFS，只沿当前所选executable的RuntimeCode Content位展开，按原slot顺序。
每条边从原checked ContentBinding取得provider node/export/executable，按成员键发现或复用。
未选位、Resource、optional Resource None都不进入代码成员。manifest本身禁止Executable
content位指向Resource；这里继续按RuntimeCode类别派生成员。合法RuntimeCode环由已发现
成员回引用表示，不无限遍历；M1 eager/no-constructor profile不凭环新增初始化协议。

同一selected executable的Service位另导出(member ordinal, 原ServiceBinding)，供完整
initial CAP和realm检查消费；不把provider executable映射到本进程，不丢弃来自库的实际
服务需求。相同InterfaceId的多来源也不在这里合并授权。service合法环与本代码BFS独立。

每成员保留原node/executable、exact PackageRevision、实际manifest object index/hash。
输出只包含从同一manifest派生的事实，不使用raw指针作为成员身份，不在这里修改
NativeLoadRecipe::materialize的geometry接口或创建RuntimeCode专属权限表。

最多64个包节点、每包64个Executable，因此成员上限4096，每成员至多64条Content边和
64条Service use。这是原输入边界的有限乘积，不再为同一事实增加另一套注册或容量表。
该host结构不证明MM具备安装所有成员的物理容量；实际quota与placement还须完整计划检查。

## Code projection布局与限制

全部整数LE。root entry u16、member count u16，然后按BFS成员序依次编码：

- package-node canonical ordinal u16（按node首次出现重编号）；
- executable index u16、PackageRevision32、object index u16、object hash32；
- 本成员out-edge count u16，每边为slot u32、provider member ordinal u16、export index u16。

package-node ordinal保留“同一node的多个variant”和“不同node的variant”的区别。输入
node重编号不影响bytes，slot/export/variant及共享关系变化则保留。最多2,392,068 bytes，
没有独立摘要域、持久导入器或运行时对象名；它只是代码布局选择分量。

Service provider选择不进入code projection，完整typed Service uses单独保留。它改变后
纯代码成员可以保持相同，但完整PackageInstance/Assembly/Action/LoadPlan/cache仍须绑定
对应服务与授权policy。不能用code projection代替完整相关投影，也不能把几何recipe凭
代码相等提升为新SourceAssembly的NativeLoadPlan。

## 验收

实际full/stripped Native corpus核对同一consumer选择两个合法provider，root entry/variant
拒绝路径，manifest成员/hash对应和独立canonical bytes，全部六种包节点重编号保持投影。
metadata corpus覆盖未选RuntimeCode位、Resource/Service分域及variant选择；测试内改写
metadata及签名不宣称重新编译后的运行结果。

同时加载同node两个variant、同variant多slot共享和RuntimeCode环还需新的真实链接corpus：
现有consumer只有一个DT_NEEDED/import，现有provider没有传递依赖，不能靠新增manifest
位或伪造checked graph代替。此项作为NativeLoadPlan联合验收前的明确缺口保留。实际
resolver/initial CAP、完整realm、Assembly外层wire及联合identity仍待完成，4.2保持开放。
