# 持久化格式

> 状态：**规格归属页，定量规格尚未建立**。本页只指向已有语义，不产生任何编码默认值。语义权威：
> - lore 对象语义与 persistent raw store 权威 → [`architecture/storage/hivebase-layout.md`](../../architecture/storage/hivebase-layout.md) §2.3；[`architecture/storage/immutable-package-store.md`](../../architecture/storage/immutable-package-store.md) §2.12
> - 当前 POC 有两个 512-byte sector block source：32MiB RAM disk（`disk_id=0`）和 64MiB FAT32+LFN raw image（`disk_id=1`，显式 FAT32、512-byte cluster）。lore `DiskBackend` 当前仅 host 机制证据（lore-store host tests），无 QEMU 盘位；正式接入由 typed block data plane（DEV-1/STORE-1）完成。这些值用于复现当前实现，不是目标持久格式或公共 ABI；正式切换必须另行固定 superblock、version、checksum、crash consistency、upgrade/recovery 和容量上限。
