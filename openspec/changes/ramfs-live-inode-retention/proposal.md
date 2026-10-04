# 保留 RamFS live inode 的对象身份

## Why

[VFS逐项审计](../poc-to-target-cutover/reviews/20261003-vfs-environment.md)确认P2：`RamInode`只保存共享tree和slot index；`unlink`立即清空该slot，下一次create复用它。持有旧`InodeRef`时，旧文件先变为空，随后读到replacement；通过旧引用write又成功修改replacement。旧directory也可随slot复用变成File。现有“hole reuse不改邻居”测试没有检查被删除对象的live引用。

这是可复用backend本身的身份缺陷，不是已经证明的formal FileHandle越权。当前旧服务按路径逐次lookup，没有正式open table；C5 E2尚未实施。[D108正文](../../../docs/architecture/system-services/filesystem-and-namespace.md)要求open后固定对象，[M1合同](../../../docs/architecture/lifecycle/m1-runtime-composition.md#7-vfsenvironment与持久版本)进一步要求unlink只去名字、有效旧handle在close前继续访问。不能仅给旧引用补一个stale错误就宣称完成该生命周期。

## What Changes

修正保留RamFS backend中NameBinding与live inode的生命周期：unlink撤名字，inode/content在最后live引用关闭前保留，slot/content不得转交另一个对象。保持有界node/arena容量与失败不改旧数据。适配既有旧provider对ino→index的内部访问，避免由可重用ordinal重建对象身份。

本change为 **IMPLEMENTED；限定backend修正与验证已完成**。正式VFS wire、grant、durable tree及normal服务仍由[C5 E1–E4](../c5-workspace-vfs-environment/implementation-plan.md)持有，不以backend回归推进VFS-1或M1。实施与验证见[验证记录](evidence/results.md)。

## Capabilities

`skip_specs: true`；消费既有inode/open/unlink语义，不新增公共handle、manager、hardlink或权限规格。

## Impact

拟修改`crates/fs/src/fs_impls/ramfs/mod.rs`及必要的`crates/sos-services/src/bin/service_vfs.rs`局部调用、定向host回归。FAT按路径重开的观察是已有C5 E2 adapter迁移边界；本项不修复FAT、不扩成正式VFS，也不引入legacy↔formal桥。
