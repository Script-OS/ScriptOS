# A3 2.3c：Package 同 query 单遍范围提取

只关闭重复selected mapping遍历。跨层成本、高低水位/预留、持续运行、normal/SYSTEM及M1仍开放。

## 修改与提交边界

ContentRange 从原完整mapping校验留存、并已供 Native profile检查的对象Vec提取范围。ProvenanceRange在原AttestationWalk接受chunk后暂存请求交集，仍等待全mapping.finish、完整attestation、全部Native profile。RecordRange取原record。三者均继续尾Ref和outer deadline，runtime仍只在helper成功后late Describe/copyout。失败的私有staging可以已写入；外部Buffer不能因此发布。

完整record/revision、每次Raw whole ObjectID、所有对象/未请求后缀、当前独立trust、provenance签名/顺序、Native门、原未知效果规则保持。临时数据只属于同query，没有跨请求cache/新authority/Raw格式。非法range在record解析后、mapping读取前拒绝；本地预算预检为原单遍mapping reads+最终Ref，绝对结束和2048 Raw-call硬上限保持。这个上限不等于nested Block工作预算。

## 实际证据

- services-host-v21完整原lib suite：308 passed/0 failed/0 ignored，1个真实执行ARM64 binary 17005528B已保留，原Cargo artifact/Running路径绑定。633输入before/after/frozen/当前/producer-v11一致；v20→v21仅package_raw.rs/package_raw_tests.rs变化。
- 正例三种range的Start数精确等于原完整首遍脚本+尾Ref，不再提供selected二遍脚本；返回range与未请求输出尾部一致。原Native后缀损坏拒绝，诚实mapping中的签名447字节损坏及倒序签名拒绝，三类尾Ref漂移拒绝。原runtime失败私有copy不改caller Buffer测试通过。按真实mapping脚本数量的exact allowance通过、one-below拒绝；原deadline/count/epoch、当前trust与Native拒绝suite保留。
- 原producer-v11：20调用RC0、17输出逐原Cargo receipt冻结，7个唯一compiler include绑定。Package ELF为实际新编译输入。原Gate1因预存sort guard lib指纹失配RC1，其图/日志保留；独立2.3e在`5851bc0d`修完整module fingerprint。随后原Package VU/call-depth Gate3 RC0，41直接输入与633源稳定，`OK _start 126976` /131072。没有提高预算或给新composition sort授界。
- native-v11冻结后清理1597704934字节，17输出和protected firmware哈希前后稳定。旧kernel-host-v20、shared/packaging-host-v19仅原proof引用，未重跑或复制旧binary；kernel/HS/Audit栈门未本轮重复执行。

同目录manifest/连续part保存本片完整实际host/frozen源/producer/Gate3/cleanup和外部草案。逐成员type/mode/长度/SHA与连续stream由实施线程核验；审查线程另记独立结果。草案v1误把private staging要求不变、把reserved尾字节当签名；Root全读后纠正v2，预检/采用再执行真实测试，历史版本保留。实际签名key只按外部路径用于原producer，未复制私有字节；外部compiler/tool/rlib blobs不归档。

本轮没有新guest，不签持续压力/满盘/双侧净额度/普通暂停与维护预留、完整formal ABI、A3整体或M1。source闭包不包含boot proof Python guard；该guard在Gate3另有exact输入身份，不混入633编译源计数。
