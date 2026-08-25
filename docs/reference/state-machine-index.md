# 状态机索引

| 状态机 | 权威位置 |
|---|---|
| guest：Ready/Running(hart)/Dead/Done（单所有权） | `architecture/kernel/process-thread-and-scheduling.md` §2.9 |
| Endpoint：Unpublished→Published→Dead（epoch 非回绕） | `architecture/kernel/ipc.md` §2.16.3 |
| HandleTable slot：Vacant/Occupied/Escrowed/Reserved/Retired | `architecture/kernel/ipc.md` §2.16.3 |
| attachment 三段事务：Prepared→PublishedUndelivered→Delivered/Released | `architecture/kernel/ipc.md` §2.16.3 |
| Buffer：CallerOwned/ReadBorrowed/WriteTransferred/Returned/Revoked | `architecture/kernel/ipc.md` §2.16.9 |
| 进程退出：Draft→Prepared→…→Finalized（D90 两阶段） | `architecture/execution/startup-and-exit.md` §2.17.1 |
| AssemblyHead 事务：Prepared→…→HeadCommitted→…→Finalized | `architecture/system-services/process-manager.md` §2.15.7 |
| 全机关机：MachineShutdownOperation → KernelQuiesced → SRST | `architecture/lifecycle/shutdown-and-reboot.md` §2.20.3 |
| 熵服务：Unseeded→DegradedNoEntropy→Ready 等 | `architecture/kernel/time-and-entropy.md` §2.23.4 |
| 进程/线程/入口/服务发布状态机分离 | `architecture/execution/startup-and-exit.md` §2.18.4 |
| boot machine facet view：Vacant→Prepared→Active→Released/Retired | `architecture/execution/startup-and-exit.md` §2.18.5 |
| UserRecord / CredentialRecord lifecycle | `architecture/system-services/identity-and-credentials.md` §2.25.2–3 |
| workspace create：Draft/prepared receipts→WorkspaceCreatedFact | `architecture/system-services/identity-and-credentials.md` §2.25.6 |
| first-user bootstrap：credential prepared→UserCreatedFact→active | `architecture/system-services/identity-and-credentials.md` §2.25.7 |
