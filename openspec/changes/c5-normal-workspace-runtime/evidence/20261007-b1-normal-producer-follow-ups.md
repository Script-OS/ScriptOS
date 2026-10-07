# NORMAL producer 后续项拆分审计

本记录只拆分已确认的原 B1/B3 工作，不修改产品、不声称完成资源、peer Buffer 或 source shape 验证。记录时基线 `7cfab9d3d6567a5207e7c0f41afd3c0558b97192`；正在实现的 NORMAL Assembler 制品另行验收和提交。代码修复不混入该制品片。

## 2.3.3 complete-source bulk shape

原 `MachineBulkBufferWindowProfile::is_well_formed` 只要求 slot 小于通用 MAX，原 root profile 不关联 actual handle count。`validate_approved_local_bundle` 核每个 handle/publication 和 root plan，却没有把 machine bulk row 与该实际 client/image window 交叉核对。当前 kernel 的原 bulk gate/materializer 仍进行本地 client/provider/mapping 检查；这是早期输入消费遗漏，不能描述为运行越权。

应另用重新批准的完整输入保留合法 local/peer shape，并拒绝 slot OOB、non-client、错误 mapping/page/security/mode。通用 profile key 不天然指定 Package/Raw 接口，具体业务对应继续由原 role-specific producer 精确合同验证。新 NORMAL artifact 的固定五 intents、peer publication 与两 bulk 精确 getter 验证保护其产出；这不关闭全局 source 输入债务。反例/修复/验收尚未执行。

## 2.3.4 NORMAL startup 下界

原 `minimum_startup_memory_usage` 只在 SYSTEM Assembler 分支计完整 Head 恢复缓冲区。原 native Assembler Entry 两侧共用 preparation，会分配该缓冲区。完整 NORMAL4 producer/source 的必要资源下界必须消费同一需求，归原 startup 资源 slice；allocator 64KiB 页与 MM 4KiB 页要区分，Ready 前释放仍须闭环。局部 artifact 映射数和 lower bound 不等于整代物理 freeze，不增加已有预算。

## 3.1.13 peer bulk 实际消费

`ordinary_bulk_buffer_window_matches_handle` 当前只接受 local EndpointClient。`capture_bulk_window_profiles` 继续要求 local provider index、AddressSpace/layout。NORMAL 的机器批准 Package/Raw imports 是 M1SystemEndpointClient；静态 import/Endpoint 准备尚未提供这条真实 bulk 路径。应沿原 receiver-local Buffer/Invocation、custody、source deadline 与双方 Budget/Audit/terminal 闭合，不能仅放宽 enum equality，更不能为 remote origin 造本地 proxy Process。

## 来源和边界

Luna 只读 census `scriptos-b1-normal-assembler-bulk-shape-census-20261007.md`，10525B SHA-256 `8d685582dac0f6fc50a7c796352367e6453da95c63fd29ff5885c2d7764f2084`。Root 独立语义报告 `normal-assembler-contract-review-v1/root-plan-semantic-review-v1/root-plan-review-v1.md`，3950B SHA-256 `8df461646760e9ecda61ec28c592e339dc972fe4f094b68c199a3bc0477c7400`。原 source/shape 事实经实现任务阅读源码与报告核对；未执行新的拒绝 corpus、Cargo 或产品 binary。

这些是原 2.2/2.3/3.1 下的独立开放子项。必要 pre-ELF Assembler 值合同和两个真实 ELF/制品闭环可先独立交付；完整 NORMAL4、唯一 provisioning、两 kernel/source/handoff、真实授权/物理资源和 guest/M1 继续开放。
