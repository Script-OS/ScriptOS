# 设计边界

区分数字 id first-fit、HPA record first-fit 与消费者收到的新 id。region_free 会 coalesce，记录序也不能保证恢复一个已销毁对象的原起点。ws_restart 没有地址保留要求，ws app 按 new_id 查询 status；不为兑现旧注释而加入 reservation 或专用 restart allocator。

准确说明 occupied target 的销毁与后续创建不是原子保留原资源的事务；创建失败可在目标已回收后返回 NoSpace。现有 run.sh 的 ws 2 同地址 fixture 仍是其固定布局下的观察，不能改称通用 restart contract。这里只修正文档和注释，不增执行测试或修改 task 完成状态。

主机观察使用原 ws_restart/ws_create/allocator，lifecycle/MMU 为模型；不据该观察宣称真实 guest 重启成功。未来正式 lifecycle 的 generation、身份及终局要求由原任务持有。
