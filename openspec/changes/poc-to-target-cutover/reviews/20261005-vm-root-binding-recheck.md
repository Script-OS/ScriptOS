# VM root/ASID owner 边逐项复审（2026-10-05）

`45b0d3fd9ce3ef74d4dfe4c76618546141e1c3ee` 闭合了原 VM topology change 的 root/ASID binding 漏项。本轮按原八项 task、R1–R4 和 design/architecture 合同核对 20 个检查点：151 次既有 host 测试、正式 C4 kernel ELF 栈门和打包资源门独立通过，没有确认新的实现缺陷，不另建重叠 change，不改生产代码或原 checkbox。

命令、源码、原输出、完整 ELF/plan/image 和 SHA-256 清单见[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/root-binding-recheck-20261005/manifest.json)。本轮结论限定在这个机制及其静态 owner 路径，不完成全 OS 审计、十一根 C4 guest、登录、shell 或普通 `/app`、`/deps` 验收。

## 同源输入与结果

host 与目标构建均使用 `70e4b739607633c94611044f42e9004ee2622db3` 的 Git blobs，554 个 tracked text 路径；正式构建再加入同一提交的 `targets/scriptos-rv64.json`，共 555 个输入路径。`vm.rs` 与被复审的 45b0d3fd 完全相同。工作树中的 lifecycle 修复没有混入副本。执行期间 HEAD 前进到 `3320ef0a`，该 StartPermit 修复由下一轮独立复审，本轮结果没有覆盖其新代码。

| 独立执行 | 结果 |
|---|---|
| default VM 既有测试 | 65/65，RC0。 |
| C4 VM 既有测试 | 71/71，RC0。 |
| C4 lifecycle D130 既有测试 | 15/15，RC0。 |
| host 合计 | 151 次执行、86 个唯一测试；两次编译均 RC0。 |
| nightly-2026-07-20，formal-c3,c4-memory-import release | RV64 ELF 构建 RC0，2,451,984 字节。采用正式脚本相同 target/features/codegen，另加 locked/offline 和 JSON 命令输出捕获。 |
| 实际 ELF entry prefix、bootstrap 栈门 | 原脚本指令前缀检查通过；`_start` 63,184 / 65,536 字节。 |
| 实际 ELF 的 51 个 S1 root | 51/51 通过；最大 `formal_progress_generation_exit_rust` 425,232 / 507,904 字节，指调用链栈深，不是单帧。 |
| 实际 `.stack_sizes` | `verify_local_table_topology` 帧 608 字节；`count_and_hash_detachable_root_leaves` 帧 4,208 字节。 |
| 仓库图/深度 checker 原夹具 | 六项预期退出码和 stdout 逐字匹配；cycles/unknown 的 RC1 是预期拒绝。 |
| production `build-kernel-artifact` | RC0；object 5、stack 65,536、page tables 262,144；plan 448 字节，image 26,763,264 字节。 |

## 20 项 task/spec 检查

| 项 | 原 task/follow-up 与合同 | 独立结论 |
|---|---|---|
| RB01 | 1.1、R1；MM-1/D130/local-external authority | 页表 pool metadata 提供 allocated/generation，稀疏 ASID binding 提供 root owner，resident attachment 提供 leaf owner；三类事实没有相互替代。 |
| RB02 | 1.2–1.3；旧观察前提 | 旧错误由私有夹具把 peer root 接为 child 产生；旧 30bddf99 只检查 PTE 入边，无法发现 ASID owner 边。没有把这些观察改写为普通用户或完整 D130 可达性证明。 |
| RB03 | 2.1、R1；bound/unbound root 构造 | `address_space_begin` 先分配 root 再分配 ASID，ASID 失败时可释放 fresh unbound root；后续 ObjectRef 失败则先 free root，再 release ASID。没有用“必须有 ASID”破坏构造 abort。 |
| RB04 | 2.1、R1；Building abort owner | `abort_building_address_space` 限 Building，完成 layout/PTE/释放预检后逆序 unmap，再 free root、release ASID 和 recycle slot；boot root reservation 失败消费此路径。 |
| RB05 | 2.1、R1；Published/Unpublished 消费者 | D130 idle mutation gate 的 prepare/commit、unpublished detach 和 D90 final release 都已核对。detach 只失效 resident PTE/关闭 target translation/清附件，不提前释放 root、ASID 或中间表。 |
| RB06 | 2.1、R1；最终释放顺序 | final release 在既有唯一 mutation gate 中先 free root，再 release ASID；release ASID 要求 active/resident 为空且 root storage 已未分配，之后才清 binding。slot recycle 没有越过这一步。 |
| RB07 | 2.2、R2；exact identity | 共同预检接收完整 `TableRef`，先由 `page_index` 检查 target live generation；target 自身按 index+generation 等值豁免，重复 exact binding/无效 ASID 仍由既有 lookup 拒绝。 |
| RB08 | 2.2、R2；树内完整性 | 原有有界遍历继续拒绝重复、环、跨级与第四层 local table、坏 non-leaf 和非零 invalid PTE；root 的 exact supervisor seal 槽才被跳过。 |
| RB09 | 2.2、R2；ASID owner 边 | 遍历后扫描原 `asid_bindings`：另一个 binding 的 root index 若属于 target 已发现集，则拒绝。peer active 与 inactive resident 都拒绝，不依赖 target 的 hart 集判定 peer 是否可回收。 |
| RB10 | 2.2、R2；stale peer binding | 使用 index 集检查 storage 归属，binding 的 generation 不同也拒绝，不因 stale owner handle 而放过被引用表页。测试中的 future generation 注入只证明这个身份条件，不证明正常 owner 流会产生该状态。 |
| RB11 | 2.2、R2；树外 PTE 引用 | 旧的其它 allocated parent 扫描保留，新增 binding 检查补足非 PTE owner 边，没有取代或削弱同根/跨根 alias 门。与 target 无关的独立 binding 不扩大当前检查范围。 |
| RB12 | 2.2、R2；prepare/free 首个 effect | prepare 经 count/hash 调用共同预检；free 在清 PTE、shootdown 与表页释放前调用它。坏输入返回 Corrupt，PTE、allocated/generation、root-ASID binding 和 closure 快照保持。 |
| RB13 | 2.2、R2；commit 最终重验 | commit 重新核 exact root/ASID/hart/leaf count/digest，并再次执行共同 topology 检查；prepare 后注入 peer link 的既有测试在任何 effect 前 panic。符合内部不可失败尾段的合同。 |
| RB14 | 2.2、R2；exact target closure | 不把 peer active/resident hart 合入 target shootdown，拒绝错误 owner 后才运行 target 的原闭环；合法独立 peer 控制在 target detach/free/release 后仍保留 exact binding 和 root。 |
| RB15 | 2.2–2.3、R3；合法 leaf alias/seal | 独立页表可映射同一 ResidentPage；多个 resident leaf 仍由附件控制。external supervisor backing 不被当 local storage 回收。相关既有 default/C4 测试全部通过。 |
| RB16 | 2.3、R3；坏状态零效果覆盖 | 新四项主线测试覆盖 active peer、inactive resident peer、stale owner index、commit 漂移；旧 commit leaf-alias 回归补充真实 leaf 与 attachment 不变。没有声称每个新 fixture 都包含 leaf。 |
| RB17 | 2.3–2.4、R3；周边回归范围 | default/C4 VM 与 C4 D130 共 151/86 通过，包含 map/unmap/protect、device、ASID/attachment capacity、fresh unbound abort 和 seal 回归。未以 151 次执行冒充 151 个唯一测试或全部 kernel tests。 |
| RB18 | 2.4、R3；预算与第一性原理 | 复用 pool seen 集与固定 ASID 数组，正式实例 pool 240、ASID 256；无新持久 registry、wire、profile 或容量。实际 ELF 的 helper 帧、bootstrap 和 51-root call-depth 均在原预算内。 |
| RB19 | 2.4、R3；目标资源/证明边界 | 从本轮 ELF 提取符号、栈尺寸、反汇编并使用原 graph/depth AWK 和递归上界；entry prefix 的 208-byte assembly frame 已验。打包 producer 接纳真实 relocation/resource 输入。未执行全 formal 脚本、签名、QEMU 或硬件 RFENCE/SMP。 |
| RB20 | 2.5、R4；归档与治理 | 完整冻结输入、命令 UTC/RC/输出、ELF/plan/image 和 manifest 保存；两次 strict、链接、归档读回与自有缓存清理。原八项和 R1–R4 声明保留，本轮不夹带其它架构债务或 C5 apply。 |

原 task 对账：1.1 的 authority/owner 合同成立；1.2–1.3 的历史观察与可达性限制保留；2.1 的构造、abort、D130、D90 owner 顺序核清；2.2 的共同预检现在同时覆盖 PTE 和 ASID owner 边；2.3 的坏输入零效果与合法控制实际通过；2.4 的有限 host、正式 ELF 与 producer 门独立完成；2.5 的证据与治理闭环完成。原八项和 R1–R4 在这个限定范围接受，不将 checkbox 扩张为全 OS 完成。

## 工件与后续

ELF SHA-256 为 `092b2747e2d341eceb181a792e8f761c051cdaefc4a156d13d4f7e0a2783a46e`；plan 与 image 的完整 hash 在 evidence manifest 和 `formal/checks.json` 归档成员中。实现方原收据中的 E0369/E0277 编译失败及修正是历史记录，本轮两次 host 编译、一次正式 kernel 构建和一次 packaging 命令均 RC0，六个 checker 原夹具含两项预期 RC1 拒绝。

原四路径提交只有 Markdown 正式数值收据，没有随提交附 ELF/stack 输出。本轮保存独立目标工件补足可复核证据，不推断旧工件是否曾存在于别处。清理仅删除本轮自有 Cargo target 和 source 副本；签名钥、既有工件、他人编译目录与并行文档改动保留。

下一步独立复审 DMA request identity 和 StartPermit terminal observation 的已实施提交，继续按各自 task/spec 核对；普通启动、登录、shell、`/app`、`/deps` 的端到端结果仍由对应阶段提供实测。
