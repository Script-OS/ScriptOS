# 持久化格式

> 状态：**规格归属页**。已固定的 versioned wire format 只包括下表所列文件；未列项目
> 仍不得从 POC 常量推导默认值。

| 格式 | 状态 | 权威规格 |
|---|---|---|
| BootService + SoS kernel bundle 内层 | v1 已固定；kernel pair mandatory | [`boot-bundle-v1.md`](boot-bundle-v1.md) |
| 受保护 boot slot 外层签名/A-B 提交 | v1 已固定 | [`boot-slot-v1.md`](boot-slot-v1.md) |
| detached build provenance | v1 已固定；不进入 PackageRevision | [`build-provenance-v1.md`](build-provenance-v1.md) |
| protected boot slot/control page | [`boot-slot-v1.md`](boot-slot-v1.md) | D123 固定 A/B slot 与双页 control state；machine policy 不来自磁盘 |
| persistent raw store data superblock/journal | 待 STORE-1 固定 | 不得覆盖或重新解释 D123 protected ranges |

语义权威：
> - lore 对象语义与 persistent raw store 权威 → [`architecture/storage/hivebase-layout.md`](../../architecture/storage/hivebase-layout.md) §2.3；[`architecture/storage/immutable-package-store.md`](../../architecture/storage/immutable-package-store.md) §2.12
> - PackageRevision/provenance 分层与 admission 语义 → [`architecture/storage/immutable-package-store.md`](../../architecture/storage/immutable-package-store.md) §2.12.5
> - 当前 POC 有两个 512-byte sector block source：32MiB RAM disk（`disk_id=0`）和 64MiB FAT32+LFN raw image（`disk_id=1`，显式 FAT32、512-byte cluster）。lore `DiskBackend` 当前仅 host 机制证据（lore-store host tests），无 QEMU 盘位；正式接入由 typed block data plane（DEV-1/STORE-1）完成。这些值用于复现当前实现，不是目标持久格式或公共 ABI；正式切换必须另行固定 superblock、version、checksum、crash consistency、upgrade/recovery 和容量上限。
