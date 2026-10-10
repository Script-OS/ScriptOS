# M1 设计提交闭包复审（2026-10-05）

本轮承接已完成的 [A–G 33片审计](20261004-m1-login-app-chain.md)与 [H–K 13片审计](20261004-m1-persistence-cutover.md)，核对尚未入库的 M1 设计是否可以独立提交。范围为已有 ADR、架构正文、十二个 M1 change 及后置 raw 回收提案；沿原 OpenSpec 分工修正文档，不新增重复项目，不修改生产源码。

基线为 `8763f99559a6cb6ca0954ef2b0dcb62120d055cb`。初始候选108文件：34个受跟踪工作树改动、74个新增文件，共96份 Markdown与12份 `.openspec.yaml`。排除 C1 四个机制源及实施方收据。历史两份审计的归档与逐项哈希均已回读：77份候选字节相同、8份漂移、23份未覆盖；字节相同只支持复用其原审计范围，不能当作本轮 runtime 验收。

## 确认事项与原项目归属

| 编号 | 发现 | 处理范围与完成边界 |
|---|---|---|
| MDP01 | C1 tasks/实施计划引用尚未入库的实施收据，单独设计提交有两条缺失链接。 | C1 原项目：改指已提交的独立复审；四源码和实施收据随后独立提交。2.1仍仅部分完成，2.2–2.4保持未完成。 |
| MDP02 | Audit及umbrella当前状态仍写没有获准协议、仅设计/未实施，与D136/D139和A1提交矛盾。 | A及umbrella原项目：投影A1 local window/typed wire有限实施；A2–A4及持续持久consumer仍未完成。C1仅记录已审工作树机制，不冒充已入库实现。 |
| MDP03 | Identity/PM/authority/IPC/D128当前段仍把交互门发布者、assembler交接、本机调用与loader死亡策略写成待定。 | D139及所属正文：同步Terminal登录控制、本地终身单assembler、有界Wired与BoundToLauncher停止策略；保留旧代exact roster及证据范围，不改写历史实现。 |
| MDP04 | 后置raw回收设计中的“M1先采用”与D137明确后置冲突。 | H-R原提案：改为后续候选维护窗口，物理回收不加入46片或M1前置。 |

上述均是已有设计交接的状态/依赖一致性修正；没有据此立新运行功能或改变已确认业务选择。全链启动、登录、普通shell、`/app`及`/deps`仍由原46片及其真实consumer交付。

## 覆盖与判断

77份字节相同文件沿两份历史逐片报告的合同/consumer判断继续使用；8份漂移另比对原归档，包括Identity/Credential现有C4接线、MM的C3/C4容量/格式与逐页关闭、D113、phase状态、C1背压合同和umbrella进度。MM数值与当前shared framing及VM leaf常量作静态核对，不把它们认定为新资源验收。

其余23份是导航/元数据、D131及M1入口投影、后置raw回收提案、CoW补充和zinit参考边界。内容保持原owner与D139选择：不引入额外bootstrap/gateway/GC服务，不用内容共享代替权限，不将格式或上游参考当作guest实现；外部机制分析沿原记录的来源范围，本轮没有新增移植或上游运行结论。H-R单独校验而不计入46片。与初始108相比，最终只有21份文档发生状态、引用或已定owner措辞修正。

## 复核与证据

最终108份输入共2,579,253 bytes，strict前后及四个C1源码与一份实施方收据均保持一致。97个Markdown来源的925条相对链接在候选Git中全部可达，heading检查没有异常；十二个M1 change、umbrella及H-R的14条strict全部RC0。这是工作树候选校验；随后提交仍须核exact文件列表和Git字节，不提前宣称remote已发布。

[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/m1-design-publication-20261005/manifest.json)保存初始/最终各108份输入、34份HEAD原字节、21份限定差异、历史哈希对账、原机械检查及完整strict日志。归档379成员、3,075,351 bytes，SHA256为`1fbcef68d405285b1b47d1c2c9eba41671b02e6b052d77f1ffd113f3819633b2`；[只读verifier](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/m1-design-publication-20261005/verify.py)已回读全归档及当前113个输入/排除路径，RC0、无漂移。报告新增证据链接另作提交前增量核对，不追记成原925条。

初始两条缺失候选Git链接与编辑期间的分时快照均保留；初次打包因观察器预期`inventory.json`而实际收据名为`qa.json`在创建归档前返回1，保存原JSON与派生映射后完成打包，没有重跑strict或将准备失败当作OS失败。文档结构通过不代表ABI实现、ELF资源门或guest执行通过；本轮0次Cargo/编译/签名盘/QEMU，不创建Cargo缓存，不清理他人的产物。
