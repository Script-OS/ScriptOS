# A3 2.3d.2：Raw Block 有限重试

每个逻辑Block Read/Write/Flush至多四次尝试，包含首次；Read的QueueExhausted与kernel WouldBlock共用计数。复用原shared四次界和既有retry helper，所有尝试使用同一absolute deadline，第四次成功可接受，最终耗尽不再yield。shared Ready preimage、wire和参数不变。四个pre-Ready bin只迁移helper名称并显式传入原KernelStatus::ResourceExhausted。

每次调用仍先完成原Invocation/snapshot/close custody。QueueExhausted沿原未提交设备请求且Invisible transfer已撤回的事实重试；Read和首次Write耗尽返回Provider(ResourceExhausted)，已有Write效果后或Flush耗尽返回Fatal，由owner先drop借用、scrub和关闭原状态。cancel、deadline/epoch、未知效果和custody错误按原状态矩阵立即停止。两个原Raw错误类型合并为Provider/Fatal；不引入新owner或持久状态。原Block其他失败状态的effect分类沿既有语义迁移，其独立架构审计不能由本片代签。

## 实际验收

- 完整services-host-v27：313 passed/0 failed/0 ignored，1 suite，1个实际ARM64 Mach-O binary 17066936B。Cargo artifact、stderr Running、保留binary及源码身份逐项核对。633源before/after/frozen/current/producer-v13相同。五组新增真实生产handler测试覆盖四次/三yield、第四次成功、混合背压、原deadline、首Write和已有Write效果、Flush即使传入false仍Fatal、late cancelled/custody错误不重试、原provider状态矩阵；不是重写实现的mock。
- 原七个custody函数逐字相同；commit_generation_plan仅错误类型名变更。完整Raw剩余117336 token chars在明确的handler/helper迁移、错误类型合并及两处具名rustfmt参数尾逗号之外相同，字符串字节保留。该源码证据验证drop/scrub/resume/recover/mounted分支顺序；没有额外执行Raw caller清理次序的集成测试。
- 原producer-v13实际20调用RC0、17输出、7个唯一compiler include冻结。新Raw原VU/call-depth门65472/131072，新Block12208/131072；kernel原51 runtime roots全过，bootstrap64272/65536，generation exit236720/507904；HS原门123552/131072。保留原函数、AWK、sort guard和预算。没有运行完整formal ABI或新guest。
- Native13冻结后实际清理1597965945B，17输出及protected firmware逐字节哈希前后不变；清理后可用82903212032B。外部compiler/tool/rlib和私钥字节不归档。

v26实际编译失败E0063来自新增测试deadline fixture漏reserved，无执行binary；v27仅补该字段后通过，失败完整633源通过v27加一个lib delta重建。外部source reader的语法失败、格式差异失败，以及Block gate wrapper猜不存在profile而在原gate执行前失败均保留，不记作产品或原gate失败。Raw gate wrapper保留的旧producer-v12先决断言、HS receipt残留v12描述标签在scope corrections中明确纠正；真实argv/ELF/源绑定均为v13。host summary当时的pending native字段由已完成producer收据明确覆盖，不回写历史。

同目录manifest与连续part保留实际host/source/producer、原gate图/日志、Root完整采用与清理收据，以及只读库存。封存时逐成员type/mode/长度/SHA、连续stream及源稳定性实际核验。审查线程的独立验收另记。

本片只封每页重试因子；整段Raw/Package query成本、DescribeCapacity扫描、高低水位、维护/终止预留、持续超过一个窗口、满盘、normal/SYSTEM净额度、A3整体和M1继续开放。
