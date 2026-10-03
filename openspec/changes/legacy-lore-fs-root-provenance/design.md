# 设计边界

根选择的权威是“哪次 FS 树发布成功”，不是“这段内容像不像树”。TREE_MAGIC、完整 parser、强哈希只能证明字节完整及编码形状，无法证明提交用途。文件内容允许任意字节；拒绝 LFST 前缀、把畸形 magic 一律报错、只使用 known_revs 或增加历史扫描长度都不能解决这一点。

先核对现有 FsBackend tips、Repo branch tip、FsStore adapter 与 C5 的 VFS Head owner。选择最小明确根引用：树提交完成且根发布成功后更新该引用，bootstrap/rollback 读取其 exact revision，再校验树；失败的文件内容提交和普通 blob 不参与根选择。引用的原子发布、恢复和错误界限必须由实际 adapter 证明，不能将 host RAM tip 称为 durable Head。原 C5 Head 设计是正式实现的唯一落点，不给旧 PID/Message 服务平行增加一套长期 root catalog。

当前 WALK_LIMIT=64 仅限制候选内容 probes；Repo adapter 在此前先读取整条修订链。观察131个commit时 bootstrap执行323次backend get并按旧策略恢复空树。根身份直达消除 FS 对任意 blob 全历史扫描的依赖；通用历史查询的分页/配额属于各正式 owner 的既有预算设计，不在此另立服务。

验证正常树发布、普通 LFST 字节、可解析完整树字节、内容提交成功后容量/提交/发布失败，以及重新构建同 backend。失败前后比较 exact root，而非只比较当时可见树。已选定根的格式损坏应有明确错误；任意普通 blob 的畸形 magic 不能被误报成树损坏。
