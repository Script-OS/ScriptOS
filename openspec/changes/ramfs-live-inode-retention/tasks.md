## 1. Live inode 生命周期修正（PROPOSED；未实施）

- [ ] 1.1 沿所有RamInode/ino→index消费者复核当前对象与容量生命周期，保留本轮错误观察的输入与输出。
- [ ] 1.2 在现有backend内分离名称删除与live inode保留，直到最后引用关闭再允许node/content复用。
- [ ] 1.3 调整必要的旧provider内部写入口，避免由metadata ordinal重建另一对象；不接入formal服务或新权限旁路。
- [ ] 1.4 增加旧文件/旧目录引用、同名/异名重建、邻居不变、最后close与容量拒绝回归，执行既有fs corpus并清理专属缓存。
- [ ] 1.5 完成OpenSpec strict与范围复核，分别回填backend事实、C5 E2迁移边界和未运行guest门。
