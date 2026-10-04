# 设计边界

编码严格与 namespace 严格是两道检查。候选条目必须先满足 codec，再满足 check_path 的编辑规则；根由 FS 隐式提供，不允许恢复显式 `/` 条目。每个非根父路径必须指向同一候选树中的 Dir，禁止不存在父、File 作父及非法分量。利用已有严格排序查父即可，不引入独立索引或路径服务。

完整候选通过后才能发布 tree/tip。旧 host adapter 当前以 LFST codec 成功解码的候选执行 namespace 校验；语义不合法返回结构化错误，且不发布 tree/tip。普通 blob 与树的用途区分依赖独立 root provenance 项，不能仅因 LFST 前缀拒绝任意文件内容。正式 adapter 应在 exact FS root authority 选中根之后采用相同语义，不能静默回落旧根。

验证正常多层树、相对路径、空/重复分量、点分量、尾斜杠、PATH_MAX 边界、显式根条目、缺父与 File 作父。此次只确认 path/parent 语义；文件 object/size 的读取成本、空对象约定和完整图闭包另按真实 owner 的合同处理，不能顺带升级整个格式。
