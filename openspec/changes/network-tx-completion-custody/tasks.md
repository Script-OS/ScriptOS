## 1. 限定修正（PROPOSED；未实施）

- [ ] 1.1 复核单 in-flight、发布后超时、used entry 与 service ERR_DEVICE 后续路径，重现当前 late-ack 和复用观察。
- [ ] 1.2 让 exact pending submission 持有 descriptor/buffer，完成共同核对 cursor 和 id；超时阻止后续提交。
- [ ] 1.3 增加迟到/错 id/异常距离/wrap/reset 回归，检查未知状态不得复用 DMA 或计为成功。
- [ ] 1.4 执行定向 host 与受控 retained-driver 故障/reset 检查，记录 backing 归还条件并清理专属缓存。
- [ ] 1.5 完成 OpenSpec strict 与证据回填；不开放正式 NET-1/DEV-2 或 C5 apply。
