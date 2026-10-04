# Package catalog 合同与当前证据同步

## Why

[Package catalog 接口](../../../docs/interfaces/service-protocols/package-catalog-v1.0.md):61 将 Buffer `operation_budget_ceiling` 与 depth/reserved 一起写成0；§310已裁定 descriptor 与 provider policy 同步为1，provider 的 DescribeLocalWindow 要消耗一次 operation。该文:13/23还分别写 Package grant/Ready 4、assembler grant/Ready 5，现行合同分别为5、6。按旧值编写 consumer 或重算 Ready 会与实际服务拒绝门冲突。

同文:25仍称 C4 exit 未达；[包存储架构](../../../docs/architecture/storage/immutable-package-store.md)和[BootstrapPackageCatalog](../../../docs/interfaces/storage-formats/bootstrap-package-catalog-v1.0.md)的当前段仍称 Endpoint、target 或 machine 输入未接；[PKG-1 Status](../poc-to-target-cutover/plan.md#pkg-1-system-package-store)亦称 runtime 尚未实现。原 C4 出口已完成独立签名输入的新盘、同盘重启、实际消费者和故障闭包；这些结论应与尚未实施的用户 staging/Promote/激活分开。

## What Changes

沿已裁定的 §256/§258/§310 和最终 C4 出口，同步 catalog descriptor/Ready 数值与限定当前证据段。依据见[逐项审计](../poc-to-target-cutover/reviews/20261003-package-catalog.md)及本 change 的[evidence](evidence.md)。

## Capabilities

`skip_specs: true`；不改变 operation、wire、Ready 摘要实现、存储格式、权限或发布语义。

## Impact

修改范围限四处文档范围：catalog 接口的上述合同/当前状态；包存储架构开头与 §2.12.2 的当前实施说明；bootstrap catalog 格式的当前交付/验收说明；plan 的 PKG-1 Status 一行。保留带日期的设计 checkpoint、原失败证据和未来义务，不重写 D92/D125 或 publication journal 历史。

C4 的只读恢复、独立 revision Ref、历史闭包与当前 trust 校验已有接线；该事实不意味着运行期用户 Promote API、Assembly 激活、首用户登录/shell、普通 `/app`/`/deps` 或长期 PKG-1 VERIFIED 已完成。本项不打开 C5 apply，也不修改实现、预算、测试、签名盘或密钥。
