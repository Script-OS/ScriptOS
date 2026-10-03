## 1. 根身份闭环（PROPOSED；未实施）

- [ ] 1.1 核对 FsStore/Repo/StoreIpc 与 C5 Head owner，固定成功树发布与普通内容提交的身份边界及最小 retained 落点。
- [ ] 1.2 恢复读取 exact 成功发布的 FS root，普通 blob/文件内容和失败写入不改变根；不靠 payload 形状、magic 或 known_revs 推断用途。
- [ ] 1.3 增加正常、LFST任意字节、完整树形文件内容、内容成功后各发布失败、重新构建同 backend 的根身份回归。
- [ ] 1.4 验证 adapter 的发布/恢复失败边界与 FS 根读取工作量；区分 host RAM、legacy IPC 和正式 durable Head，清理专属缓存。
- [ ] 1.5 完成 strict/证据回填；若先删除旧路径，用 exact removal/替代验证关闭，不代签 C5 VFS/Workspace/M1。
