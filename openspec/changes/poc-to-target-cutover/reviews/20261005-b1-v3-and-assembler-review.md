# B1 v3 值层与真实 assembler 启动接点审计

独立审查 `a04064ac83bbd133b63e5ffa8da4f65131da306f`，确认新 golden assertion 使默认 shared test target 编译失败：`policy_digest()` 仅在 `boot-handoff` 下存在，调用却放在该 feature gate 外。原 B1 已追加未勾选的 2.4，修复范围限于这条 hash assertion 的 gate 和双 feature 验证；生产 v3 preimage、固定索引及 B1 2.2/2.3 不因此修改或完成。

v3 的实际源码字段/hash 顺序符合上一轮规格；构造器只校验无权威值，尚未证明真实 ELF→pair→manifest→HB 批准。另按 B1/F1/BP3 核对旧十一根 producer 和正式 assembler Entry：旧 grants/object 引用不能直接重排成 9/4，旧 pre-Ready Identity 调用不能用于 assembler→loader→Identity 顺序，旧 Ready 后只有 sleep。它们是 D139 已确定的迁移工作，不是本轮新发现的 C4 runtime bug。输入、编译对照和未运行范围见[证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-v3-and-assembler-20261005/README.md)。

## 逐项对账

| 接点 | task / spec 与实际代码 | 独立结论与落点 |
|---|---|---|
| VP01 | B1；M1 source §1.1。`boot_policy.rs:727–859` 在同一 profile 保存 revision/plan/image 三个摘要，拒绝任一零值。 | 不新增审批实体；public 非零值不是 actual pair 或运行授权。后续真实 producer 和 HB 必须对账，不能从测试常量生成机器批准。 |
| VP02 | topology v3；`boot_policy.rs:904–930` 按 kind→revision→plan index/digest→image index/digest→root digest/roles→九 raw bindings hash。 | 字段顺序及 v3 域符合规格。四个 pair digest 分别变化的既有断言执行通过；向量 `b438828b…b18295a4` 只约束该值层 fixture，不是独立实际工件。 |
| VP03 | canonical local layout；`kernel_plan_object_index()` 从固定 roles 长度×4 派生，image 为 plan+1。 | SYSTEM 36/37、normal 16/17；长度已固定为 9/4，无 caller 索引参数或整数溢出路径。不能把这一派生算术称为 runtime wrong-index 拒绝测试。 |
| VP04 | shared 默认 feature 为空；hash 方法有 feature gate，测试本身没有。新增 `boot_policy.rs:1741–1749` golden assert 无条件调用方法。 | **确认 P2 编译回归**：固定 a040 的真实 default test target RC1/E0599，定位 1742。boot-handoff 成功不证明 default；原 B1 2.4 限定修复，保留 default 值层覆盖。 |
| VP05 | 精确因果对照；a040 与直接父 `a0e724de` 的 89 shared 输入只差 `boot_policy.rs`。 | 父 default test target 编译 RC0、原 topology case 1 passed/222 filtered；a040 default library 编译 RC0；a040 boot-handoff 在完整 636 Git 输入下 RC0、同名 case 1 passed/264 filtered。相同冻结 workspace 的 default Cargo test 另返回 RC101/E0599；没有执行其测试，因为编译未通过。缺陷属于测试编译边界，不是生产库或 v3 runtime 故障。 |
| VP06 | B1 2.2；`build_c3_common/mod.rs:47–58,105–117,253–316,401–540` 与 `c4_profile.rs:55–135,283–303` 固定十一参数/角色、四 object/root、image indices 与 exact masks。 | 旧 assembler image 为 43；M1 SYSTEM/normal assembler 对象位置分别要求 35/15，必须从相应真实 ELF/局部布局生成。搬字节或只改数组顺序不重写 plan/object/grants，原 producer 不交付 9/4。 |
| VP07 | B1 初始 grant；`machines/qemu-virt-m1-c3.rs:549–623` 旧 assembler 六 handles 是 Self/Clock/Package7/Identity8/Raw5/MM1。 | SYSTEM index8 已是 assembler，无 Identity root；normal 四条不包含 Package7/Identity8/Raw5。本机 client 需 B3 可信 exports/局部重铸。M1BootEntryRole byte 与 generation-local RootRoleId 是不同域，不能按 9/11 数字比较强制改 RootRoleId。 |
| VP08 | `assembler_root.rs:124–145,208–317` 重验旧三组 catalog/Identity/raw mapping、bulk profile、grant revision、InitialHandlePlan；native `assembler_runtime.rs` 也要求三组窗口。 | 删除 dependency mask 的 Identity 位不会消除实际调用与映射。B1 必须同代重生实际 plan/context/handle/image/profile 与源码 consumer；保留原 Ordinary/ownership/unknown/D90 合同，不将测试元数据当物化许可。 |
| VP09 | D139 assembler→loader→Identity。正式 `bin/assembler.rs:141–147,203–219` 调 `assembler_prepare::prepare`，其 `prepare_with` 首先调用 Identity `DescribeRecovery`；错误回到 pre-Ready failure。 | 直接沿用会得到 assembler 等 Identity、Identity 等 loader、loader 等 assembler 的条件性前置环。当前 C4 先有 Identity，再有 assembler，是既有正确部署；M1 要替换早期消费者，不能忽略 Identity 错误或把空历史当用户批准。 |
| VP10 | F1/F2/BP3；native `bin/assembler.rs:169–197` Ready 后只 clock/sleep；旧六 handle 无 ordinary LaunchAuthority/PM client。 | C4 Ready 只证明其 preparation；不是首 loader StartCommit、配置交接或 ordinary launch 服务。B1/F1 共同批准并实际铸造本地 scoped launch/PM/MM、Package、自域 raw/初始输入与 normal exports，F2 交付真实首 ordinary 服务。 |
| VP11 | D139、F2、BP2/BP3 的唯一 assembler 与 owner 分工。 | SYSTEM/normal 可复用同一批准 profile 驱动的 assembler 主链，每 VM 保持本地 Head/launch owner；normal client 来自可信通道，不能借 SYSTEM 原 handle。Identity/Credential 在 loader 后作为普通服务；之后的用户 admission 仍核真实 Identity。不增加第二常驻 bootstrap assembler。 |
| VP12 | 原 B1/F1/BP3 交付与范围。 | 已将实际入口/consumer 门补入原 B1/F1 计划。2.4 编译回归单独最小修复；2.2/2.3、F2/BP3 的真实 producer/grants/执行仍开放。没有因缺失目标实现而新增平行项目或在本轮重写旧 runtime。 |

## 验证边界

Root 直接冻结两版本各 89 tracked shared 输入，默认编译无需外部依赖；feature 对照冻结当前 tree 的 636 个仓库构建输入及原 Cargo.lock，运行 `--locked --offline` 的真实 shared library test target。两个成功执行使用同一个既有测试名，分别属于父 default 和当前 boot-handoff，不叠加成两种独立产品场景。实施方的全套 265/265 仅转引其提交收据，Root 没有复跑全套。

本轮未写产品测试或修改实现；新任务只要求 assertion gate 与双 feature 验证。生产 assembler 的源码顺序和缺少的 launch/grants 是静态事实，条件性 M1 前置环没有作为 guest deadlock 复现。没有新 RV64/栈资源门、签名、QEMU、source lease、同盘重启或登录/shell/`/app`、`/deps` 运行结果，未访问实际私钥。
