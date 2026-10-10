# B1 根对象语义切片与实际 PM/MM 输入审计

固定提交：`e44e19aa46058406f6bc1619d76e2ce37470ea59`。新增 host gate 与既有解析/字段核对一致，独立复验通过；未确认新的已提交代码缺陷。原 [B1 2.2/2.3](../../c5-normal-workspace-runtime/tasks.md) 继续开放。证据见[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-root-semantics-20261005.tar.gz)和[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-root-semantics-20261005-manifest.json)。

| task/spec 项 | 固定代码与证据 | 结论/剩余边界 |
| --- | --- | --- |
| B1 2.2：已批准 root 工件还须有可解释语义 | `m1_boot_source.rs` 复用 shared 三类 root parser 与 `RootImagePlanView::validate_image_bytes`，再核 profile 的 ABI、PackageRevision、EntryContract、workspace/identity/charge、grant revision/count。 | host gate 已交付；11 个现有 source tests 独立通过。 |
| B1 2.2：initial intent 与 publication 类型 | gate 镜像 SoS `ManifestBootRootPolicy::allows_handle_plan` 的分类：Provider→Endpoint、Gateway/Clock→MachineFacet、Device→Device，其他→None。实现方补齐此前反馈的 Device/None 负例。 | 分类一致；不代表完整 intent/provider/permit/设备资源核对已迁移到 M1 consumer。 |
| B1 2.2：语义不能由摘要替代 | 临时公开入口测试构造十份值层合法的不同批准 profile：PackageRevision、EntryContract、identity/charge/startup/loader/grant revision、handle count，以及全 normal roster 的 workspace ID/generation。保持原工件 bytes/digests，均拒绝。 | 一项临时 test 内 10 行语料；实际用到公开 `encode_approved_m1_boot_source`，不是仅调用私有 validator。 |
| B1 2.2：局部 image 引用 | 第二项临时测试让 root0 plan 声明 image object7，单独 parser/对应 image 校验有效，且 topology 批准其新 digest；完整 bundle 结构有效，公开入口仍拒绝。 | 固定四对象/root 布局的本地 image index 核对有效。 |
| B1 2.2：实际 PM/MM 与 9/4 roster | `process-manager.rs:32–40` 依 feature 导入 C3 7/C4 11 根 count/slot，`:59` 取固定 clock，`:80` 循环固定 root count；其现有测试明确验证 7/11。MM 同样选 C3/C4 固定操作/role 表。 | 当前实际 ELF 尚不消费 M1 9/4 的局部启动输入；只裁剪旧 bundle 或另签 grants 无法完成 producer。是原迁移任务的未交付范围，不是旧 C4 的故障。 |
| B1 2.3：完整启动语义/运行权威 | 既有 SoS `boot_generation.rs` 另核跨 root permits、endpoint source/provider、MM handoff/control、DMA/bulk windows、Ready/内存/布局与 grant deadlines。host receipt 明确保留生产 provenance、真实工件、资源和私有 handoff 边界。 | 当前合成 root 没有完整启动 grants；不得称为已通过真实 SoS 启动语义，更不能勾选 2.3。 |

依据为[切片 receipt](../../c5-normal-workspace-runtime/evidence/20261005-b1-root-object-semantics.md)、[原实施交接](../../c5-normal-workspace-runtime/implementation-plan.md)与[source 无环构建合同](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md)。producer 尚未接线时，不把预期 PM/MM 行为伪装成当前支持。PM/MM ELF 的早期编译投影只能含同 provisioning source 中不依赖自身 ELF 的 count/roles/grants/ops 等事实；完整 root 工件摘要产生后，再生成 kernel 局部批准输入。若让 root ELF 读取含自身工件摘要的后期 profile，会新增构建环；本次没有这条新路径的实现或执行证据，不另记旧 runtime bug，也不引入第二份 runtime policy。

独立执行固定完整 638 Cargo/crates/machines 输入。沿上一轮[固定源归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-elf-bundle-reconciliation-20261005.tar.gz)继承不变文件，以 Git blob/mode 核对本提交；产品输入差异仅 `m1_boot_source.rs`。顺序复用 Root 先前实验已结束的专属 target，没有使用共享 target。未加 overlay 的 source tests 11/11；仅在副本 test module 插入两项独立测试后 2/2，共 13 个通过的 test functions。没有重跑实现方所报完整 packaging lib 141/7 suite。

最初临时矩阵把 startup ABI 写成固定数值2，而本提交当前 ABI正是2，误将不变值当成负例；该接受行为正确。最初两个临时 tests 为1通过/1失败，日志与旧 overlay保留。改成各 revision 在实际基线上加1后，十行语料与第二项引用测试全部通过。该错误是 Root测试 oracle 错误，不是OS回归，也不计作新的通过语料。

本次没有生产 root ELF/provenance 构建、完整 machine manifest、签名 raw、guest/QEMU、登录、shell 或 `/app`、`/deps` 应用执行证据。审计归档复读完成后清理本轮专属源码/target，保留原始命令、输出、两版临时测试和所有 source manifests。
