## 1. 候选树语义（旧 host lore-store 已实施）

- [x] 1.1 核对 codec、check_path、require_parent_dir；恢复路径/父目录规则与编辑面一致。
- [x] 1.2 候选树发布前校验路径、长度、隐式根与父目录闭包；错误拒绝整树。
- [x] 1.3 回归正常层级、非法分量及 PATH_MAX 边界、显式根、缺父及 File 作父；验证根 stat/ls 和条目 stat/ls。
- [x] 1.4 bootstrap 与 rollback 在候选树发布前验证 namespace；rollback 验证失败保持 store branch、current、tree、tip 不变。该实现只适用于保留的 host adapter，正式 exact-root 接缝仍由 C5 owner 验收；不扩展 symlink/授权/对象图。
- [x] 1.5 完成 strict、证据与缓存清理；不代签正式 namespace/ResolutionRoot/C5 门。
