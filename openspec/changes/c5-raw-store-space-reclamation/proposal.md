# C5 raw store 有限空间回收

## Why

D133确认持久CoW方向。当前ReleaseObject只释放domain claim；raw格式允许M1不做cleaning。
重复修改和删除会继续消耗append空间，不能以fork共享成功代签长期可再分配空间。

## What Changes

在既有raw owner内闭合无claim对象退出索引、live record迁移、anchor提交、reader/base保留以及
segment最终复用；定义维护reserve和预算。业务tree可达性及Release由各原owner负责。

状态：**PROPOSED / M1后置backlog**。[D137](../../../docs/decisions/D137-workspace-persistent-fork.md)已确认物理回收不作为M1硬门；M1保证逻辑删除和满盘明确拒写，不虚报空间退款。目录保留既有标识，不表示仍属C5必需交付；apply未开。
设计输入见[CoW方案](../c5-workspace-revision-projection/cow-storage-design.md)。

## Impact

STORE-1、VFS-4及snapshot数据面；raw-store、shared raw core、storage format/interface与真实掉电语料。
不新增GC服务，不改变Package/Audit/Identity历史保留政策，不实现全盘透明去重或任意并发的online collector。
