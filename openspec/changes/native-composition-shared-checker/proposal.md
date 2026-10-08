# 共享 Native composition checker

F1 2.1.1 已交付机器批准 source 的实际读取。后续 guest source→checked plan 需要完整 Package/provenance、State、Namespace、Capability、Deployment 和 LoadPlan 检查；原实现仍位于 host packaging。单独迁入现有 `package-native-core` 的 `no_std + alloc` 边界，让 host 与未来 guest 共用同一实现，避免复制验证逻辑或把 source hash 当作完整 checked plan。

本 change 只关闭代码复用前置。不会新增 crate、runtime owner、authority、格式、操作号或普通启动路径；完整 F1/F2/M1 保持开放。
