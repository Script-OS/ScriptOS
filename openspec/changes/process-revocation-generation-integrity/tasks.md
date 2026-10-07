## 1. 独立 Process generation 债务

- [x] 1.1 保全固定 0f69dd3 的只读源码审计、完整消费者范围与独立设计决定；不把 source QA 当作运行测试。
- [x] 1.2 在原生命周期 fixture 执行四项功能红控制，核对 allocator、boot abort、plain/published completion、ACK/tombstone 和正式 publication；unpublished 尾部以共同 helper 源码与既有 rollback 控制核对，执行边界见 evidence。
- [x] 1.3 在原 owner 统一 Process 有效代际与退役/选择，保持 completion、pending ACK、重放及错误拒绝语义。
- [x] 1.4 验证边界/普通复用、原普通 Prepare→self Stage→非空 Commit 和正式 projection，执行适用 host/RV64 门，保存执行证据并清理本 agent Cargo target。
- [x] 1.5 OpenSpec strict 与独立 review 通过后单独 commit/push并核对 exact remote；提交和远端的实际回执由实现 owner 保留，完整 M1 保持原任务状态。
