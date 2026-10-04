# FAT目录offset按实际可见项计算

## Why

[VFS审计](../poc-to-target-cutover/reviews/20261003-vfs-environment.md)确认P2：`FileOps::readdir_at`明确非零offset跳过N个entry，但FatInode先按底层iterator序号skip，再排除`.`/`..`。一个含a.txt/b.txt/c.txt的子目录在offset0、1、2都返回完整三项，offset3仍返回b/c，offset4仍返回c；应按offset0实际返回顺序跳过N个可见项。

观察穿过真实FatFs mount/lookup/readdir，在内存FAT卷运行；没有修改实现，没有guest或formal用户consumer证明。RamFS的逻辑列表和fake backend均以返回列表做skip，旧FAT adapter不能悄悄给同一内部合同另一种语义。

## What Changes

修正FatInode的offset计数，使被过滤的点目录项不消耗公开entry offset；保留原可见顺序、名称/type和错误出口。新增子目录与root的可见项边界回归。

本change已按 [tasks](tasks.md) 实施并完成定向验证，记录见 [evidence/results.md](evidence/results.md)。它是保留FAT backend的局部枚举缺陷，不为M1添加FAT依赖，不修复path-reopen，不新增formal目录cookie协议。正式VFS reader及snapshot/epoch仍由[C5 E1/E2](../c5-workspace-vfs-environment/implementation-plan.md)交付。

## Capabilities

`skip_specs: true`；既有FileOps offset语义，不新增公共handle、state table、manager或第二份规格。

## Impact

修改`crates/fs/src/fs_impls/fatfs/mod.rs`枚举循环及feature-gated host回归。普通FileOps/其他backend合同、Cargo依赖、镜像格式、权限及C5状态不变。
