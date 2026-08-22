# 持久化格式

> 状态：**规格归属页，定量规格尚未建立**。本页只指向已有语义，不产生任何编码默认值。语义权威：
> - lore 对象语义与 persistent raw store 权威 → [`architecture/storage/hivebase-layout.md`](../../architecture/storage/hivebase-layout.md) §2.3；[`architecture/storage/immutable-package-store.md`](../../architecture/storage/immutable-package-store.md) §2.12
> - 当前 POC 有三个 512-byte sector block source：32MiB RAM disk（`disk_id=0`）、64MiB FAT32+LFN raw image（`disk_id=1`，显式 FAT32、512-byte cluster）和 32MiB lore raw image（`disk_id=2`，LBA0 含 magic/version）。这些值用于复现当前实现，不是目标持久格式或公共 ABI；正式切换必须另行固定 superblock、version、checksum、crash consistency、upgrade/recovery 和容量上限。
