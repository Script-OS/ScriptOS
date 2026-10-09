# Tasks

- [x] 1.1 核 Package query → GlobalAlloc → NativeHeap → AnonymousMemory 的实际失败/终局/rollback 和 request 身份，明确可恢复容量与 pending/unknown/phase/layout 错误；记录当前 fatal-memory 边界和本文 scope。已核16个当前producer22同源/F1确切源成员、共享verifier普通分配及Drop清理；实际Ready前v2摘要只证明Heap64poll落在Take末尾，不证明provider状态/Close/rollback。见[边界记录](evidence/20261009-current-memory-boundary.md)与[源码身份](evidence/20261009-current-memory-source-manifest.json)，其余实现/Native验收仍OPEN。
- [ ] 1.2 沿原 Package/heap/唯一 MM stream 固定 query 内存的同一 absolute end、epoch 与有限 reap grace；保持 Ready 前的 machine bootstrap 边界。
- [ ] 2.1 在已确认 quiescent 回退点交付当前 query 的可恢复容量拒绝；保留原 fail-stop 处理未知 custody，不复制 allocator/verifier，不发布部分输出。
- [ ] 2.2 真实 Native 复核：容量拒绝、caller Buffer 不变、terminal/rollback/句柄收束、随后同 provider 可服务；pending/unknown 保持失效，超期不再发起业务 MM。
- [ ] 2.3 完成相关 host/实际 RV64 与原 MM/Package 门及真实 producer/guest 证据；固定源码、请求与产物身份，单独交付并清理本片独占产物。完整 F1/F2/M1、普通 MM Prepared/Start 和登录/shell/app/deps 不由此勾选。
