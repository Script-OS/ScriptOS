## 1. 候选树语义（PROPOSED；未实施）

- [ ] 1.1 核对现有 codec、check_path、require_parent_dir 与实际 adapter，固定候选树的 path/parent 不变量。
- [ ] 1.2 在发布根前统一校验全部规范化路径、长度、隐式根与父目录闭包；错误拒绝整树。
- [ ] 1.3 回归正常层级、各非法分量/PATH_MAX边界、显式根、缺父及 File 作父，确认 stat/ls/read 一致。
- [ ] 1.4 验证错误不推进 tree/tip，并与 exact root 选择衔接；不混入 symlink/授权/完整对象图迁移，清理缓存。
- [ ] 1.5 完成 strict/证据回填或 exact 旧路径删除证明，不代签正式 namespace/ResolutionRoot/C5 门。
