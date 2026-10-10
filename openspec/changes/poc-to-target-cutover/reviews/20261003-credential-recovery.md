# Credential enrollment 与只读恢复逐项审计（2026-10-03）

审计输入 HEAD：`e20740efc55f5a0ef5e3bed14fcf189632c7a6da`。本轮按 IDENTITY-1 C4边界、task5.1/5.4 和 record/enrollment/security specs核对24项，未确认新的实现缺陷。定量与当前接线文档冲突归[限定同步项目](../../credential-recovery-contract-reconciliation/proposal.md)，PROPOSED，未实施。5.5是assembler preparation，不把它当Credential任务。

## Scope and evidence

权威为 [D117–D120](../../../../docs/decisions/D117-identity-and-credentials.md)、[D128](../../../../docs/decisions/D128-interactive-activation.md)、[架构 §2.25](../../../../docs/architecture/system-services/identity-and-credentials.md)、[CredentialRecord](../../../../docs/interfaces/storage-formats/credential-record-v1.0.md)、[enrollment journal](../../../../docs/interfaces/storage-formats/credential-enrollment-journal-v1.0.md)和[security profile](../../../../docs/interfaces/service-protocols/credential-security-v1.0.md)。本轮不审尚未运行的 trusted secret input、KDF、attempt/rotation、verify/session/admission 实施。逐文件当前源码、声明和SHA见[库存](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/credential-recovery-20261003/credential-recovery-evidence-inventory.md)；Atlas scoped结果以物理文件复核，不以空结果证明不存在调用。

## Clause review

| ID | task/spec 条款 | 实现与本轮判定 |
| --- | --- | --- |
| C01 | 唯一256B canonical CredentialRecord | parse先核 exact长度/MAGIC/revision/type/MBZ，再核非零id/store/user/token和状态，拒绝尾随与截断；encode完整预检后写固定前缀，错误不写、成功保留尾部。golden/framing corpus通过。 |
| C02 | exact profile，秘密不格式化 | 参数固定 Argon2id v0x13、65536KiB/3/4、salt16/tag32；零salt/verifier不是哨兵。secret字段借用原bytes，RecordInput/CredentialRecord无Debug/Copy/Eq；codec不执行KDF、不证明随机性，owner继续承担分类/擦除。 |
| C03 | 同版本不可变绑定与窗口状态 | 同版secret用constant_time_eq分别比较后按位合并，id/User/store/candidate/token/generation不变，ChangedSequence checked加一。Prepared→Active/Revoked、Active→Active/Locked/Revoked、Locked→Revoked，Revoked终态；EMPTY唯一、非零失败数时epoch非零且not_before>last_attempt，Active<100/Locked=100。这不执行退避、解锁或轮换。 |
| C04 | 原Identity创建关联不是当前授权 | check_identity_creation复用原UserRecord/hash/creation类型，绑定独立store/User/candidate/token；Created还核Credential tuple，Prepare/Aborted仅可关联Prepared/Revoked。原Created关联不签发session，也不代替当前账户状态。两项绑定测试通过。 |
| C05 | 单Head enrollment格式与高水位 | 160B SOSCEJ01、Prepared奇数/terminal偶数、genesis id1/sequence1、checked terminal空间/后继、独立Head域；Aborted烧号，下一Prepared id精确加一，不跟UserId相等、不扫描对象挑最大sequence。 |
| C06 | terminal同时保留两个原提交链 | HistoryEntry先限长解析再核credential raw hash、generation1、ChangedSequence1/2、EMPTY/state/phase及Identity event hash/phase。Prepared→terminal同时核同verifier不可变绑定和Identity相邻原Prepare，不能换事件/secret或自行Abort已Created用户。 |
| C07 | 完整历史、预算和重复创建 | check_history独立expected store/Head、genesis→tail全部顺序/链接；None只配空entries，同Identity store/UserId不能再次Prepared。单writer只一条未终结enrollment，summary active_credentials只是该v1链事实，不是当前许可或CryptoReady。 |
| C08 | durable双方Head是唯一visibility | 本轮1项durable测试在原ObjectPut/RefCAS/mount/RecoverOpen路径检查64个四提交点CAS快照；旧/新完整结果、Aborted烧号、RecoverOpen后观察保持及合法但在Identity Head之外的Created/Activated拒绝。仅host真实raw盘模型，不代签guest非空账户或服务级丢回复重试。 |
| C09 | 失败撤销并擦除全部本地恢复 | RecoveredHistory.recover先invalidate，错误再invalidate；包含未提交current slot和unused tail，journal/credential/Identity bytes逐一zeroize，Drop同样清理。source失败、部分写入及旧summary失效测试通过；进程死亡不执行Rust Drop，仍依赖原D90。 |
| C10 | Identity来源固定且跨响应一致 | 即使Credential Head缺席仍先Describe Identity；独立session store和捕获Head/sequence/created_users固定，每次Resolve重绑event及该tuple。变化报IdentityHeadChanged；缺失/错误/超长响应不当空库。当前Endpoint来源由runtime初始handle保证，核心无法认证任意字节。 |
| C11 | 64事件完整有界取数 | local max与64取小，Head ordinal超限只读journal后拒绝，不再读credential引用；读对象须完整160/256 bytes和原raw hash/store，不截断、循环不无限增长。64通过、65/缺前缀/坏对象失败且擦除。 |
| C12 | secret storage不通过反转临时搬移 | 原bytes从固定数组尾向前填，最终有效尾部已为oldest first；HistoryEntry只借用已核原bytes，MaybeUninit只将精确count视为初始化，不建堆/持久索引/可Clone秘密记录。 |
| C13 | 实际raw只读自己的domain3 | runtime先DescribeSession再ReadRef，NotFound只表示该Head缺席；对象NotFound为错。原Receive先用本代boot context/role/operation表授权domain3三项读取，Credential不获domain2或write权限。provider专项此轮只读源码，未计入34项。 |
| C14 | 两类MM窗口与分类state/stack | shared布局与producer识别独立24页SystemSecret state、1页Secret raw、1页Ordinary Identity、SystemSecret stack；窗口均ZeroedPrivate RW/NX/zero source、WriteTransferred/key1/2。额外可写/错class/alias/route按Credential专用门拒绝，不从固定mapping index推导authority。 |
| C15 | 公开descriptor只用Ordinary控制页 | Snapshot在无outstanding时复用Identity页，先复制公开descriptor、同步独立immutable Snapshot、无论成功失败擦整页、成功才Start；不Snapshot Secret栈或将verifier复制到Ordinary。6项runtime tests核这些顺序，真实uaccess/CSR不是本轮host证明。 |
| C16 | 原Invocation terminal与两个Close | Start后close Snapshot，再take_terminal/close原Invocation；超时只cancel/收割同一调用，late Success不提升恢复事实。Snapshot/Invocation close失败均停机；未知owner不触页，不为清零而破坏custody。timeout/close/sentinel corpus通过。 |
| C17 | 归还后有界读/hash/copy与擦整页 | consume_page只在typed terminal/close证明后创建页view，callback无trap、不能带出借用，成功和parse错误都zeroize整页；raw完整total=copied和hash核验，Identity长度受caller output/页约束并由core重验。host页不是真实PTE/分类回收证据。 |
| C18 | MM Pending原请求重试与独占 | 两profile用ID1/2各自首次deadline，只有Pending yield后最多4次原请求重试；take/close先完成。错GVA/页长、相同Buffer或非规范/未知结果拒绝，错误交Entry fail-stop/D90，不重发未知操作。 |
| C19 | 真正Entry恢复完成才Ready | bin核Entry/argv0/NoEnvironment/absent provisioning、ProcessSelf role，获两MM页，在linker分类state原地构造并恢复，成功才Ready。之后idle SleepUntil；没有provider Receive、Entropy client、默认凭据或登录分支。失败用原ReadyFailed/ExitDeclare及D90。此次静态核对，未复跑guest。 |
| C20 | 工件身份与完整准入不混写 | producer重验plan/image/context/handles/provenance、实际mapping/profile和五槽，boot专用门拒绝partial/extra profiles及class/route漂移。4项synthetic artifact通过；formal ELF测试1 ignored，boot专项未运行，不宣称新RV64构建或整代运行。 |
| C21 | Secret联合门已接，仍须原owner链 | memory_control:1094/1130按Credential root/role/Entry、complete profile集合、live provider接口/route和owner mapping分别派生Secret raw/Ordinary Identity；class对调不能回generic门。boot_generation:2172/2219及C4实际route已有接线，不是仍仅Entropy→rng。此轮源码证据不代签新非空secret全链/D90验收。 |
| C22 | Ready与业务窗口唯一合同 | **[P2] 确认文档冲突**：security:75 v1与shared:747 v2/同文:98不同；security:90–92的call/grace 1,000,000与shared:653和runtime finish使用的100,000,000,000不同。idle sleep仍1,000,000正确。沿§160/§422/§438同步，不改常量或wire；归限定PROPOSED项。 |
| C23 | 当前接线说明须与C4出口一致 | **[P3] 确认过期当前说明**：security:112–116仍称Secret门仅Entropy→rng、十一根未接；record:6/91和架构:114–115仍列raw实际恢复待接。仅更新Credential当前段，原历史切片与真实KDF/attempt/session门保留；Identity当前段沿既有项目处理。 |
| C24 | 真实用户激活依然未完成 | C4恢复Prepared/Active只是内部enrollment状态，空库Ready不建立credential、不授权bootstrap/login。trusted seat/CryptoReady enrollment、attempt预扣/持久全局门/等价dummy、KDF取消擦除、rotation/revoke/session、exact admission和登录/shell/普通`/app`/`/deps`仍待C5；D131设计门与apply状态不变。 |

## Validation and preservation

[测试摘要](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/credential-recovery-20261003/test-summary.json)为8条命令、34个唯一既有host tests通过：shared18、system-services11、packaging durable1/artifact4；另1 formal ELF case ignored，不计passed。原stderr的64快照仅属本轮Credential durable1项。host corpus覆盖非空合成verifier与失败擦除；原[C4出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)证明有限空库启动/重启/根死亡，本轮没有重演。

原runner/log/UTC/RC/allowlist环境、baseline Git输入、声明与清理记录见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/credential-recovery-20261003/manifest.json)及[只读验证器](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/credential-recovery-20261003/verify-evidence.py)。runner源码输入清单误列不存在的shared/src/credential_boot.rs，原None记录保留并更正解释；实际常量在system_boot.rs，由根代理独立核baseline SHA及测试声明，不把缺席项算哈希证明，不重跑Cargo。

专属target初始不存在，清理前625872KiB，已删除。无新增测试、Rust/权威正文/fixture/签名链/ELF/QEMU/cross/worktree修改；原C4 fixture保留。全任务仍ACTIVE、C5 apply未开。
