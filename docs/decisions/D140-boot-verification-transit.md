# 启动内容验证的信任链传递（D140）

> 状态：2026-10-29，Package 查询已复用 Ready 前的完整准入，按需读取目标范围；Assembler 与 MM 已复用 Kernel 封存 Source 的完整哈希与绑定 observation，取消该 Source 的第二次逐块读取；Kernel 页表准备与 generation materialization 也复用同一认证 bundle；目录收集仍有重复验证，尚未完成本 ADR 或冷启动 ≤10s 验收。
> 权威正文入口：[M1运行组成](../architecture/lifecycle/m1-runtime-composition.md)（本文修订其启动验证段）。

## 背景：实测事实

1. 签名机器 manifest（离线 producer 产出）已钉死 bootstrap catalog 的 object_id、长度与 `Catalog::commitment()`；commitment 是对**完整目录字节**（含每个 action 的全部对象内容摘要与 provenance）的 BLAKE3。该绑定进入 `bootstrap_catalog_binding()` 并在 guest 侧由 manifest 签名链验证。
2. M1 guest（TCG）实测：9 个 SYSTEM 服务 Ready 全程 ~600–880s，其中 package 服务首次全量内容验证 ~170s、assembler 对同一批对象的二次逐字节重读重验 ~600s。宿主 BLAKE3 吞吐 2177 MiB/s，guest TCG 折算 ~0.5–2 MiB/s（10³–10⁴ 差距）。R1（raw-store 会话级已验对象凭据）已消除窗口级二次方放大，但**首遍全量验证**仍保留在 guest。
3. macOS/RISC-V 无 HVF/KVM；TCG 是当前唯一执行环境。在 TCG 下对全部启动内容做逐字节哈希与 10s 交互就绪目标数学不兼容。

## 决策

1. **验证分工沿签名链传递**：guest 运行期对启动内容的字节准入，以 manifest 签名 → catalog binding（object_id + commitment）为信任根；验证 obligation 是「读到的目录与签名绑定一致」，**不再**对每个已入目录对象的 payload 做第二遍独立全量哈希。
2. **raw-store 首读验证保留**：raw-store 对对象的首次读入仍完整验证（树路径 + header + payload 链）；R1 的会话级凭据使同对象后续窗口读只做活性查找。本 ADR 取消的是 package/assembler 各自再发起的**第二遍**内容遍历，不是首遍。
3. **assembler 消费目录摘要而非重读**：assembler 的目录检查以签名 catalog 的每对象摘要为准做结构与依赖闭包校验；需要对象字节时经 package 的已验内容通道获得（package 已完成首遍全验并持会话凭据）。
4. **验证传递的前提**：签名链锁定 catalog 与 PackageRevision，revision 锁定 manifest 中的对象摘要；实际 payload 与这些摘要的对应关系仍由 raw-store 首读和 Package 的首遍完整准入建立。只有沿同一个不可变 winner、同一启动信任策略和稳定的前后 revision Ref，后续读取才复用该准入事实。运行期活性（对象仍存活、代际未变）继续由 raw-store 树查找保证（R1 快路径已保留）。不能仅凭目录摘要宣称任意读入字节已经验证。
5. **不引入新实体**：不新增缓存服务、跨服务哈希协议或持久 receipt 对象；目录/凭据/会话均落在既有 owner（manifest、catalog、raw-store、package）内。

6. **MM 复用实际封存事实**：MM 仍独立检查输入字节、目标与完整组合计划；创建前从每个实际持有的 Source 读取固有 observation，比对 store/publication/trust/object kind/hash/length/permissions 全部绑定。Kernel Seal 已完整哈希并冻结同一内容，MM 不再以 480 字节分块重新读取整份 Source。此处没有信任 Assembler 转发的 observation，也不取消 Source 实持、活性或映射所有权要求。

## 明确修订的旧约定

- `package_raw.rs` 中「the original full Native/current-provenance checker is the sole byte-admission gate」注释所隐含的「每个消费者各自重读重验」语义：字节准入的**事实源**仍是 package 的首遍全验 + 签名链；assembler 侧不再复制该遍历。
- 不改变 D139 的分阶段启动组成、Audit 闭合前缀或 Terminal 交互门语义。

## 验收与限制

- 落地后 M1 观察（9 Ready）时间线中 package+assembler 段的验证部分应降至目录校验量级（目标：整体 TCG 交互就绪 ≤10s 的必要前提，非充分——登录链 C5 3.1 仍需完成）。
- 首遍验证语义不可削弱：raw-store 首读、树活性、签名链校验的既有测试全部保持。
- 需要新增差分证明：同一镜像下「传递验证」路径读出的对象字节与旧全量路径逐字节一致（复用 R1 差分单测模式）。
- 若未来引入非 TCG 执行（真机/HVF），本 ADR 的性能动机减弱，但其密码学等价论证独立成立。
