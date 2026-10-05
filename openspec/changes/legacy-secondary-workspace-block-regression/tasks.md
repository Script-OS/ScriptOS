## 1. B 块读取回归分流

- [ ] 1.1 分别保全首次A→B与A→B→A→B往返的实际工件/源来源及扇区2144结果；核原PM传参、实际DMA/backing、queue提交/完成/退休时序和FAT请求，不从合并IoError推断根因。按[逐项边界复核](../poc-to-target-cutover/reviews/20261006-legacy-block-boundary-review.md)关联原VM与同一已发布请求；重复head 0或前台切换不证明完成归属或设备移交。
- [ ] 1.2 确认根因后记录最小修改范围和回归条件；区分既有消费者修复与原C6/C7退役替代，不添加固定offset猜测、无证据重试或legacy升级旁路。
- [ ] 1.3 完成选定修复/替代验收，保持A NORMAL控制并复验B读取cmp、进入shell及生命周期；H和完整VERIFY按独立修复分别汇合，不放宽失败断言。
- [ ] 1.4 完成OpenSpec strict、来源/结果证据与专属产物清理；保留D124正式modern-only与普通C5登录/app-deps边界。
