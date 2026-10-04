## 1. 最小修正（宿主闭环；guest 验证待启动布局修复）

- [x] 1.1 复核 allocator 返回值、prefix/scatter 坐标与实际 MMU 消费者，保全错误链及模型限制。
- [x] 1.2 已有散帧时只追加散帧；无散帧时保留连续路径，成功保持布局/大小一致，失败不留部分效果。
- [x] 1.3 增加连续、持续散帧、邻区释放再 grow、shrink/free/reuse 和 destroy/recreate 回归，逐项核对 GPA→HPA。
- [ ] 1.4 在保留旧路径时完成实际 guest 映射与回收验证，按原 barrier/所有权要求检查收口，清理专属缓存。
- [x] 1.5 完成 OpenSpec strict 与回填；若先删除旧路径，用 exact removal/替代证据关闭，不代签正式 MM/all-hart 门。
