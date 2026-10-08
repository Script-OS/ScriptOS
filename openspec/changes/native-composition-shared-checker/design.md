# 设计

## 原 owner 与最小依赖闭包

`package-native-core` 已承载无 I/O 的 Native ELF/profile/provenance/load recipe 验证，并使用调用者提供的 `alloc`。完整 composition 检查同样只消费不可变输入并派生有界表；不属于 host 文件写入、签名或 machine artifact 构造。

移动原 thirteen-module 闭包：dependency/state/external/namespace 及 namespace projection、initial capability/service/capability/deployment、selection encoder/importer/correspondence、load plan。已有同层 private helper 保持 private，已有公开组合入口保持公开。packaging 从 core 导入同一类型和实现，继续拥有工件构造与现有 signed-fixture integration tests。不会保留两个实现或以 path include 让 core 依赖 host 源目录。

`Vec`、`String`、宏和 BTreeMap/BTreeSet 使用 `alloc`；原表上限、检查次序、错误、borrow lifetime、canonical bytes 和摘要域保持。原 `raw_store_seed::object_id` 不能成为 core→host 依赖；把这个纯 canonical payload hash 函数归入原 shared RawStore 格式 owner，原 seed 与 composition checker 共用原域和 exact bytes。它不验证 claim、Ref、发布来源或存储容量。

## 认证与运行边界

原完整 SOSNSEL2 importer 重建 Package/provenance 与独立 Namespace 等输入；SOSWSEL2 仍要求完整独立 checked composition 的字节对账。remote finals 不能反过来作为自身独立 evidence，不能为 workspace projection 增加自证式 `with_checked` 捷径。源码移动不把未认证输入变成 grant，也不新建 Assembly/Head。

这一步不接 Package 服务读取协议、完整闭包强保留、guest allocator 准入、machine scoped LaunchAuthority、普通 MM Prepared 或 PM handoff。已有 host 上限不是 guest 内存预算；实际 consumer 必须在后续 F1/F2 下核真实资源与生命周期。

## 验证

在独占 target 保存真实命令、受控环境、RC 和日志。运行原 core unit/doc 与 packaging signed-fixture integration/golden/canonical import/placement 正反门；通过 RV64 none-elf 的 core 编译验证无 host std/I/O 依赖。核移动前后只存在允许的导入、doc crate 路径和 Raw hash 接点差异。格式/ABI/机器输入没有变更，不用这次静态编译重述前一片 guest 验收。
