# BootstrapPackageCatalog v1

C4的无用户包/装配准备输入；依据D125/D131及[十一根实施设计](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
本格式固定exact package/依赖选择和action seed，不是用户Assembly、capability或启动授权。

## 格式与边界

全部整数little-endian；无对齐填充、未知版本拒绝、reserved必须零、长度必须覆盖全文。
上限为32 + 64×72 + 149892 = 154532 bytes，能放入原raw单对象256KiB payload。

| offset | bytes | 含义 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSBCAT1` |
| 8 | 2 | revision = 1 |
| 10 | 2 | header bytes = 32 |
| 12 | 2 | action count，1..64 |
| 14 | 2 | reserved = 0 |
| 16 | 4 | dependency forest bytes |
| 20 | 4 | total bytes |
| 24 | 8 | reserved = 0 |
| 32 | count×72 | action seed表 |
| 后接 | forest bytes | 原shared dependency_forest完整component |

每个action seed为entry u16、executable u16、name byte length u16、reserved u16及64-byte
UTF-8 name槽；未用name尾部为零。name按原Action声明规则：1..64 bytes、非`.`/`..`、无ASCII
control/DEL/斜杠/反斜杠，按原UTF-8 bytes严格递增，不隐式排序或合并alias。
entry/executable低于原manifest表上限；是否实际存在/属于该entry及Native code closure由完整
包检查决定。不同name可以选同一包/entry，不得按相同PackageRevision合并独立图节点。

forest沿用已存在的root-first BFS canonical格式，其版本由本外层v1选择，不再复制图codec。
root count必须等于action count，root i恰好对应action i；每node携带exact PackageRevision，
边携带原Content/Service选择。原无隐藏组件/完整可达覆盖、sharing/cycle与reserved规则不变。
该forest是provisioning给assembler评估的显式选择输入；不携带User/workspace数字、realm、
state、namespace、grants、资源承诺或已激活Assembly。C5必须绑定真实admission及完整选择，
不能把catalog摘要当AssemblyRevision或从catalog恢复旧handle。

## 摘要、导入与存储

Catalog commitment = BLAKE3(`ScriptOS Bootstrap Package Catalog v1\0` || u64LE全文长度 || 全文)。
expected值由唯一machine provisioning source提供；parse或磁盘自报值不产生信任。
原raw ObjectId仍按raw对象域计算，不能与catalog commitment互换。catalog位于Package domain
的原raw对象/claim闭包，普通应用不得进入BootBundle。临时§139已接离线raw provision：catalog直接按原raw ObjectId定位，原Package domain保留claim；
完整PackageRecord和revision RefCAS索引进入同一新文件。selector交付和四root initial
contracts仍在5.1继续接线，本格式完成不代表十一根机器工件已生成。

临时§140将构建前的预期输入收敛为shared `CatalogBinding`：store id、原raw ObjectId、
全文byte length和catalog commitment，四项一起固定。它是可const构造的Rust输入，没有新增
磁盘wire或ABI布局。构造器仅检查非零标识/摘要与有界长度，`check_catalog`另行核对独立观察
的store、实际全文长度、完整canonical语法及两个摘要；`for_catalog`供离线构建材料派生输入，
不证明材料来源可信。不能从本次读盘结果派生expected再自证。

provisioner现在要求预先给定此binding，四项全部匹配后才创建新文件，不再事后返回locator
让调用者补绑。Package运行时仍须从已授权原raw domain句柄读取并核对实际store与claim；
assembler经同代Package接口消费结果。绑定类型本身不代替该来源验证或manifest准入。

shared codec只证明canonical结构。host构建器从原checked DependencyBindings派生forest，
逐action核对原entry contract及真实Native code closure后编码；导入器先比独立expected
commitment，再按forest node顺序用真实manifest、所有objects与当前独立provenance policy
重跑DependencyBindings::check_forest和逐action检查。错误entry、换provider、坏原对象、
撤销/错epoch均失败。成功仅得到可继续评估的无用户依赖图，不证明raw claims、revision索引
publication或运行权限；Package实际读盘/当前trust与assembler的同代Endpoint消费由5.3/5.5接线并纳入最终C4出口。

## 当前实现与验收

shared有界无分配codec、host真实Native构建/导入与离线raw provisioning已有实现及host corpus。C4 target Package Entry 已接入 machine CatalogBinding、catalog全文与独立 revision Ref 校验，Ready 前完成历史闭包及当前 trust 检查；assembler 在同代 Endpoint 上读取 receipt/全文，核对 action/node 数量和 exact revision 后持久 preparation。最终 C4 phase exit 的同链新盘、同盘重启和真实 consumer 范围见[验收复核](../../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)。本轮审计另有142项唯一既有 host tests 通过、1项 formal ELF ignored；其606个 raw Write/Flush 快照和 RecoverOpen 属 host durable model，不是 guest/QEMU 或物理掉电证据。上述 C4 consumer 无用户，不覆盖运行期 Promote、Assembly 激活或普通 `/app`/`/deps` 执行。正反 host 测试覆盖独立wire、四项绑定不匹配、所有截断、reserved/长度/名称/根覆盖、相同consumer两合法provider、entry variant、原对象/签名/epoch与完整导入。
