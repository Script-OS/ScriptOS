# 初始能力 staging 与 PM transport：既有交付合同缺口

基底 `c2a41ffa61abb3fc3d190611b411d16b3e5d289c`。这是现有 C5 2.1/F1/F2 required initial-capability 交付及第7项 provider 责任的静态接续记录，不是已复现的生产故障，不新增重复任务或交付勾选。

## 当前可以证明的事实

`EntryContract::parse/encode` 要求 ProcessSelf、Namespace 都为 Required；NoEnvironment不豁免。`InitialCapabilityBindings::check` 明确只连接静态输入，不认证grant、不stage句柄。`CollectedLaunch` 目前仅保所选instance、projection、Sources和startup contract，没有完成初始grant的实际交付。Namespace projection不是NamespaceHandle，原 assembly-persistence-design 的“首 ordinary Namespace”仍未实现。

既有 `start_stage_process_self` 与 `start_stage_handles` 在成功后将原source table中的StartPermit标记CoordinatorPinned，并绑定Prepared.coordinator。此状态保原source/目标staging与终局提交关系。

当前Assembler→PM的ordinary typed Move是明确的fresh、zero-staging lane：

- `lifecycle_ordinary_start_ipc::preflight_ordinary_start_permit_ipc_move` 拒绝source permit已pin、Prepared.coordinator非空、target table pending非零或不quiescent。
- `capability::prepare_ordinary_start_permit_request_attachments` 是接收typed proof的专用入口，它显式拒绝CoordinatorPinned StartPermit，shared attachment校验也拒pin。`prepare_request_attachments` 是没有proof参数的generic入口，不授权StartPermit绕过。
- 原production ordinary start接点真实调用上述typed gate，不是仅有未调用helper。

因此，**先在Assembler stage，再原样Move到PM**不能直接组合。当前普通child空initial table实际可以进入原StartCommit；这是已交付的窄机制范围，不等于满足合法EntryContract，也不能以argv/ExitDeclare/ProcessSelf actor冒称真正required slot已安装。

PM先取得permit再stage也不是现有已交付替代方案。通用StartCommit确实从同一source table重核/发布原escrow；`preflight_initial_handles_for_process`、`publish_initial_handles` 不会靠permit数值重建source。当前ordinary PM owned wrapper在通用核查之前又拒source pin和Prepared target.pending!=0，commit明确assert staged_count==0。不能把通用primitive的能力写成actual PM lane已支持staged grants。

这些限制共同保护original source table、escrow、exact coordinator、grant bounds/revocation与LA/parent staged charge。单独去pin、清coordinator、放宽某一个Move检查，既不交付原Source escrow，也不提供合法的初始grant来源。

## 后继最小合同必须回答的问题

1. 谁根据已批准的不可变Assembly和machine scoped grant取得每个真实typed source；ProcessSelf intrinsic、Namespace与ServiceProvider分别是什么来源，不能由static choice自证。
2. 谁是staging coordinator，source table及Move escrow实际归谁。若由PM stage，须交代PM从何取得那些真实source；若需交接，须定义原pin/coordinator/source escrow的完整事务，不预设一定搬pin或修改Kernel。
3. 哪个原组合门在所有失败预检后提交staging、permit custody、StartCommit与first Ready；Cancel、deadline/revoke、coordinator/provider死亡和unknown如何沿原所有者终结，staged/parent debit如何只结算一次，旧generation不得污染新槽。
4. provider ownership由哪条合法producer取得，怎样在同一lifecycle/IPC gate登记sticky obligation。Boot签名表路径与Live动态路径分别核，不能只等publish才登记；不能假定此项必然依赖完整Namespace，也不能假设新provider无须授权来源。

规范入口仍是现有tasks的2.1/2.1y与F2/2.1y.3a、required initial-capability/Namespace开放范围，以及healthy-progress下的ordinary provider窄验收（原159）。本记录不增新ID、不选择新control object/owner表/registry，不改变现有global Move、BootWired、Root/profile、权限或预算。

## 来源与验证边界

主要源码：`lifecycle.rs` 的两种stage与通用commit；`capability.rs` 的CoordinatorPinned/attachment gate及initial source/escrow collect/preflight/publish；`lifecycle_ordinary_start_ipc.rs` 的fresh typed Move与ordinary owned PM commit；`production_runtime_ordinary_start.rs` 的实际接点；Shared EntryContract、package-native-core initial checker和Assembler CollectedLaunch。

root、既有review agent及Luna分别只读核上述现行源码；Atlas scoped search解析到实际方法，最终判断依据是逐段源码，不以pending/空caller查询证明全仓不存在。本文只记录已确认接口不变量，没有新运行复现、build、Native/Guest或成本声明。原173/174有限完成状态保留，PM deadline/revoked cleanup/Reply terminal及其他父项不变。
