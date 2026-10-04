## Context

当前64个固定node、8KiB arena属于单线程POC backend；`Rc<dyn Inode>`可跨unlink存活，但每次lookup构造的新RamInode只记同一tree的idx。节点没有live引用保留事实，`Node::EMPTY`同时撤名字和回收内容。观察直接调用未修改的fs crate，没有typed handle或用户guest。

## Goals / Non-Goals

最小闭环是保证一个已返回inode引用不会变成另一个对象，并实现unlink后有效引用的原对象存活；最后关闭才允许回收。保持邻居内容、容量和错误原子性。rename、hardlink、同步/持久CoW、公开FileHandle、DataGrant、跨线程backend和FAT open全部不在本项。

## Decisions

1. 将目录中的名称可达性与既有inode的存活事实分开。优先在已有内部inode记录表达引用保留，不增加独立registry或公共实体。具体存储方案须理解RamFs/lookup/create/unlink及service的所有index调用后选择。
2. 已unlink且仍live的文件继续保留原bytes/mtime/type；目录引用也不得被替换成File。无名称的对象不能被root lookup重新取得，但既有引用在未关闭、未撤销情况下仍指向原对象。
3. node与arena只在该对象最后live引用释放后可复用。延迟回收会真实消耗容量：资源不足返回现有NoSpace，不提前占用他人的slot，不靠增加容量掩盖错误。保持rewrite失败时原bytes/len/mtime不变。
4. `ino()`用于内部metadata，不是可重建授权或live对象的token。核对旧provider的`file.ino()-1`写入口，改为由exact inode保有的操作入口消费；不借这个局部修正发布formal ABI。
5. 回归必须保留旧InodeRef，完成unlink、不同名字/同名重建、旧引用读写、directory/file换型、最后close及容量复用。邻居不变与无live引用时可回收作为控制组；测试通过不能代签grant revoke、durable commit或guest。

## Implementation

Node记录现在分别表达slot已占用、名称是否链接和存活的RamInode wrapper数。create/lookup建立exact wrapper时计数；Rc克隆共享同一个wrapper，只有最后一个Rc释放时才进入其Drop。unlink直接按当前目录中的NameBinding定位slot，只清除绑定并保留已unlink且仍live的Node与content；最后一个wrapper关闭后才清空slot，使node与arena allocator都能回收它。live目录项查询只遍历已链接Node。

为避免 `ino()-1` 再查全局RamFs slot，`service_vfs::tmp_write` 现在通过刚查到的 `InodeRef::write_at` 写入；协议的显式append sentinel先映射到该inode的 `size()`。RamFs不再公开按slot index写入的service helper。被unlink但仍live的目录保留原类型与空目录读取；该旧目录引用不能再创建不可达的子项。

## Validation

命令、结果、consumer复核与证明限制见本change的[验证记录](evidence/results.md)。

## Risks / Trade-offs

延迟回收减少当前可用node/arena，属于原有资源承诺的真实成本。不得用stale拒绝替代目标的unlink后存活，也不得承诺最后close立即退回持久raw物理空间；本backend的arena回收和C5的raw引用可达性是不同层级。
