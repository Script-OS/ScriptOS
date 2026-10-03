## Context

架构、接口和实现各自持有职责、定量规则与当前证据；这里只消费已确认的 v10.0 hard cut 与 C4 验收。C5 durable Audit 待裁决，普通启动尚未贯通，当前不新增 runtime 事实。

## Goals / Non-Goals

让 producer 可从 Native 文档构造当前被支持的声明，并让实施者区分 host 已验收和真实用户路径剩余门。保留带日期历史记录；不修改 ABI 常量、wire、profile 身份、签名输入或 C4 产物。

## Decisions

拟将 notes offset 72 的“当前7”和 semantic profile 的当前 KernelABIRevision=7 改为精确 10，并引用 v10.0 及其继承规则。NativeAbiId v2 的 LP64/StartupData 语义与 KernelABIRevision 独立；requirement 正文继续以完整 bytes 摘要绑定当前 exact revision，不自行重新分配标识。

Boot ELF E21补充同因的RootImagePlan producer当前字段：boot-bundle §2.6应与实际root producer及checked SoS准入的KernelABIRevision=10一致。formal kernel plan中的ScriptOsKernelImageAbiRevision=1、KernelBootstrapAbiRevision=1和root loader/startup各自revision仍保持独立；不做全文件数字替换，不重建产物。

证据段按当前 task 4.2 和 C4 出口引用已有完整 self/profile/provenance、合法 host provider closure、source-bound unsealed LoadPlan/identity corpus。保留真正未完成的 runtime MM 安装/封页、ordinary launch/initial handles、namespace/VFS、登录与 shell，以及 NATIVE-1 后置支持集。不得把 host materialized buffer 或静态 `/app`/`/deps` 描述视为执行授权。

## Risks / Trade-offs

不做全仓数字替换。旧 ABI 文档和有日期 checkpoint 仍表达历史；只修当前入口。当前 corpus note 的字节提取用于证明声明值，不替代完整 self/profile/provenance 或 QEMU 验证。本轮未重新运行 QEMU。
