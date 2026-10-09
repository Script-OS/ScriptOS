# Tasks

- [x] 1.1 核 Package query → GlobalAlloc → NativeHeap → AnonymousMemory 的实际失败/终局/rollback 和 request 身份，明确可恢复容量与 pending/unknown/phase/layout 错误；记录当前 fatal-memory 边界和本文 scope。已核16个当前producer22同源/F1确切源成员、共享verifier普通分配及Drop清理；实际Ready前v2摘要只证明Heap64poll落在Take末尾，不证明provider状态/Close/rollback。见[边界记录](evidence/20261009-current-memory-boundary.md)与[源码身份](evidence/20261009-current-memory-source-manifest.json)，其余实现/Native验收仍OPEN。
- [ ] 1.2 沿原 Package/heap/唯一 MM stream 固定 query 内存的同一 absolute end、epoch 与有限 reap grace；保持 Ready 前的 machine bootstrap 边界。
  - [x] 1.2a 在唯一 AnonymousMemory stream 绑定一次外层 absolute end；每次 Clock 核同 epoch，业务 Snapshot/Start/Wait 不超过该 end，已开始原 Invocation 的 reap 不超过该 end + 原固定 grace；idle 后清除绑定，pending/unknown 不得替换 end 或开始更高 request。沿原 Package 完整验证和临时对象 Drop 区间接线，Ready 前 None 保留原 bootstrap policy。实际host43两完整suite382/0/0、五新增边界、producer24原20-call/RV64及Native13/kernel/bootstrap/HS门通过；本片未执行guest query，取消/Native恢复仍OPEN。见[有限证据](evidence/20261009-fixed-query-mm-deadline.md)。
  - [ ] 1.2b 核并接通外层 query 取消对新 MM 业务准入的约束；沿原 owner 固定取消与 Start 的判定边界，不改变 MM Own 的 charge owner/预算，不把单次 liveness 观察与随后 Start 的竞态当作完成。当前 Package Reply USE-only、MM拒绝delegated，客户端没有外层取消接线；期限实现不能代签本项，完整1.2保持OPEN。
- [ ] 2.1 在已确认 quiescent 回退点交付当前 query 的可恢复容量拒绝；保留原 fail-stop 处理未知 custody，不复制 allocator/verifier，不发布部分输出。
- [ ] 2.2 真实 Native 复核：容量拒绝、caller Buffer 不变、terminal/rollback/句柄收束、随后同 provider 可服务；pending/unknown 保持失效，超期不再发起业务 MM。
- [ ] 2.3 完成相关 host/实际 RV64 与原 MM/Package 门及真实 producer/guest 证据；固定源码、请求与产物身份，单独交付并清理本片独占产物。完整 F1/F2/M1、普通 MM Prepared/Start 和登录/shell/app/deps 不由此勾选。
