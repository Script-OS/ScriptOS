# C4 selector、assembler持久输入与整代切换裁决

2026-09-10。按用户已授权的推荐架构决策推进，供统一复核。实施顺序固定为：
**5.1 selector交付 → domain 4持久准备 → 5.6联合切换**。前两项可以分别实现和验证；
第三项是现有整代验收门，不是继续拆出占位Ready的许可。本文件解除临时§195列出的
selector/domain 4设计阻塞，不证明对应实现已完成。

## selector交付

采用**StartupData的显式BootRoot provisioning扩展**。这是新ABI设计，不是借用现有argv、
env、action display、保留位或execution context字段。Startup ABI升至revision 2，生产
producer/parser/Native runtime及boot验证一起迁移，不保留旧版兼容分支；原argv_count=0
和NoEnvironment要求保持。BootContext仍只观察本代generation/role/workspace。

StartupData增加有明确kind、offset、length的canonical provisioning区，放在原只读startup
mapping内。内容只允许已定义的typed字段，采用shared有界codec，不开放TLV/JSON或任意
配置blob。Package和assembler Entry分别要求自己的kind，普通启动及其它不使用该输入
的root必须明确缺席。generic parser只检查字节，不能由“有此字段”推导BootRoot权威。

- Package输入：完整CatalogBinding，以及当前machine的ProvenanceTrustPolicy epoch与
  完整有界trusted-key roster。只给digest不足以让Native完成实际验签。
- assembler输入：完整CatalogBinding。四domain共用同一physical raw store，因此Identity
  resolver所需expected_store直接取该binding.store_id，不增加可相互漂移的第二个store字段。
- 输入不承载raw handle、UserId、WorkspaceAdmission、AssemblyRevision或启动许可。

唯一machine provisioning source在root工件生成前固定这些值；CatalogBinding纳入machine
generation的canonical输入/摘要，provenance继续使用其原有唯一字段。root producer把各自
exact投影写入StartupData。最终完整generation构建必须把StartupData全文重新解析，与独立
machine输入逐项比较，拒绝错root、错binding、错roster/epoch、缺席、截断及非canonical字节。

boot/StartCommit继续验证签名generation、root image与startup mapping绑定以及R/NX属性；
BootRootMaterializer之后由原MM handoff/registry接管。Native先验证实际BootRoot/Entry身份，
再从StartupContext读取有界typed view。不新增kernel catalog服务、opcode、HandleType或
第二套bootstrap映射权威。该区沿原root image bytes/plan认证，不新增BootBundle object。

不能把selector编译或patch进ELF。CatalogBinding属于部署输入，不能改变相同可执行内容的
SYSTEM PackageRevision。其变化应改变部署工件与machine generation身份；execution context
仍保存原始包身份。Ready contract只固定输入schema与验证义务，也不能通过把selector/
roster的取值塞进Ready digest，间接混入PackageRevision。上面选择的是producer生成的
独立StartupData，不是ELF中的配置段。

无环构建顺序：ordinary包/证明与完整catalog → 独立provisioning输入（store/binding/public
trust policy）→ 原raw离线provisioning并回读 → SYSTEM root ELF及其带startup输入的工件 →
完整machine profile/manifest → kernel及signed bundle。provisioning输入不引用最终machine
摘要、boot image摘要或包含自己的root PackageRevision，catalog也不把这些控制面root作为
反向构建依赖。不能先从磁盘观察出值，再把该值写回expected以完成自证。

## domain 4：只持久化无用户准备输入

采用一份immutable **BootstrapPreparationRecord** 加一个固定 **BootstrapPreparationHead**
Ref。它保存“准备哪些输入”，不保存“本代已经Ready/已认证/已激活”。不增加Prepare/Terminal
journal：这里没有需要烧号的主体分配，也没有跨对象的业务原子事务，单个Head CAS足以提交
这一份可重新验证的准备输入。

record v1固定128-byte header，随后是原完整SOSBCAT1 bytes：

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | magic SOSBPR01 |
| 8 | 2 | revision=1，LE |
| 10 | 2 | header bytes=128 |
| 12 | 4 | total bytes=128+catalog length |
| 16 | 32 | CatalogBinding.store_id |
| 48 | 32 | CatalogBinding.object_id |
| 80 | 8 | CatalogBinding.byte_length |
| 88 | 32 | CatalogBinding.commitment |
| 120 | 4 | normal_workspace_count=1 |
| 124 | 4 | reserved=0 |
| 128 | variable | 原canonical catalog全文 |

它完整保留action seed/forest/exact revisions，不另存可漂移的平行选择表。上限沿原catalog
154532 bytes，record最多154660 bytes，落在原raw单对象256KiB限制内。完整语法、原catalog
raw ID与commitment都必须重算。对象身份使用原RawObjectId，不新增PreparationId。
Head键为BLAKE3(`ScriptOS Bootstrap Preparation Head v1\0`)，只在assembler的domain 4解释。

assembler经当前授权的Package接口取得完整catalog和当前验证结果，核对独立expected；
经Identity重新读取当前恢复状态。现有DescribeCatalog只给摘要/节点观察，尚不足以准备
action/forest输入，应在同一Package接口增加有界ReadCatalogRange，只能读其已绑定catalog，
不开放任意raw object ID读取或跨domain访问。仍用原Ordinary WriteTransferred窗口分块交付，
全文接收/解析存储按真实预算接线，不为绕过heap随手塞一块156KiB静态BSS。

持久流程是原ObjectPut Begin/WriteChunk/Commit，再对exact旧Head ID/sequence做RefCAS。
Head已指向相同有效record时复用，不重复提交。孤立对象不是准备事实。下代恢复先读取
实际session/Head并验证完整record；与当前selector一致也必须重新取得当前Package/Identity
验证，不能从旧record恢复Ready、用户认证或运行权限。结构合法但catalog已过期时，重建
当前输入并以exact CAS替换Head；损坏或来源失败不能当空库。旧对象claims暂保留，容量不足
失败，不在此加入GC。raw写入效果未知仍立即fail-stop，下代恢复后再取号。

record不保存User/membership、Credential状态、Identity恢复观察、易失句柄或BootGeneration。
这些事实由各自当前provider负责；已有用户记录也不能成为本代已认证用户。

assembler的raw operation子集固定为：DescribeSession、ReadRef、ReadObjectRange、
DescribeCapacity、BeginObjectPut、WriteObjectChunk、CommitObjectPut、AbortObjectPut、
CompareExchangeRef。不给ReleaseObject。DescribeCapacity仅作容量观察，不承诺事务预留。
assembler因此需要真实raw client及其MM窗口；当前只有Package/Identity双client的工件合同
必须随此扩充并联合核对，不能把domain 4操作借到其它client槽上。

四个domain绑定和四个put staging slot在同一raw generation启用，每域至多一个活跃put；
其它domain的operation按自己的实际业务合同选择，不因本裁决统一开放全部raw操作。
staging复用原typed arena/stream table，归原SystemSecret存储中转与D90擦除闭包；实际字节、
物理页和Audit成本纳入5.6预算，不保留零页staging却发布新Ready。

## 整代门与本次发现的实现偏离

46 objects、十二条StartAfter、PM十个child permits、MM/raw Ready及权限/资源表保持一次
联合切换。允许独立ELF、producer和故障测试；只有四domain/staging、selector、catalog完整
验证、assembler持久准备、实际initial授权/MM窗口、source/class/栈/heap/Audit预算及D90/D130
闭合后，才能生成并运行十一根signed generation。Ready语义变化应修订相应contract版本，
由同一完整profile派生，不另建live C3/C4兼容分支。

当前未提交草稿有两项必须修正，它们不是新的架构选择：

1. package.rs在journal恢复后就Ready，再以catalog=None提供Unavailable；assembler.rs只
   acquire_windows就Ready/idle。Ready必须移到上述完整准备成功之后，不能以“尚未激活
   profile”保留一条后续可能误验收的成功路径。
2. package_catalog.rs把每个revision的Published/Existing journal terminal作为已发布的
   必要条件，与已定离线provisioning无服务journal的合同冲突。发布事实来自真实revision
   Ref、winner record、全部对象/claims及当前trust；journal只恢复服务Promote历史。空journal
   不能否定离线已发布catalog，也不得通过补造journal来迎合当前测试。catalog receipt应表达
   原winner record ID/Ref sequence和exact revision，不能伪造一笔服务operation的phase。
   沿当前128-byte header，节点改为revision[32]+winner record ID[32]+Ref sequence u64，
   64节点最多4736 bytes，Describe响应窗口随合同扩大为两页Ordinary，不截断节点或维持
   原3200-byte假上限；实际MM/profile、预算与consumer同步更新。

优先实现selector完整producer→Native消费→错绑定拒绝闭环，同时修正这两项偏离；随后按
本文件完成domain 4及原raw故障语料，再进入5.6。无需再次等待这三项架构许可。完整C4与
普通用户执行验收仍然开放，本文件本身不改变任何运行权限表或生成十一根镜像。
