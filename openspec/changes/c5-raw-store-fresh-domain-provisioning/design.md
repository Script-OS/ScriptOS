# 原 owner 内的最小实现

单域入口和多域入口共同进入一次原 formatter/验证/AtomicNewFile，再在一次 Open session 中对各显式 domain 顺序执行原 ObjectPut/RefCAS，每次 COW 写后重新从实际文件挂载。

所有输入在创建临时输出前校验：非空种子、唯一非零业务域、每域严格 ObjectId 顺序、256 KiB payload 上界、严格 Ref key 顺序、Ref 仅指向同域 seed 对象。全局重复 ObjectId 拒绝：当前 fresh put_new 只接受 Insert，本 change 不扩展 Existing 对象的跨域 claim semantics。

几何和有限容量沿原 RawStoreGeometry/ledger/COW plan；Action ResourceLimits 不是 RawStore 容量批准。已发布文件不可更新。unknown publish 仍由原 AtomicNewFile 表达；无 output 表示 preflight 验证失败。

此 Ref 是普通业务域持久引用，不改变 PreparationHead，也不自动递归保留 Package closure。
