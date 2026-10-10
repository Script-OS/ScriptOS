# B3 目的端当前 provider 与原 Request 的目标核对

固定生产 parent `462923bcc89723c11c452644936d6d8cf35855dc`。本片只完成原3.1.8的当前目标事实及 recorded policy shape 预检，完整3.1/B3继续开放。

## 原 owner 的消费

从原 ledger 取 canonical Package/Raw materialization receipt，沿实际 Lifecycle StartFact 重接 authenticated SYSTEM local source、完整本地 instance、Active、Ready 与真实 Live provider。原 provider HandleTable resolve canonical receive/wait capability，并核 owned/current Endpoint revocation stamp；沿原 Published route、sealed provider、canonical interface/revision/operation-set 与 publication identity 得到当前 Endpoint 和 observation。Native 原广告生成复用同一条链，失败仍撤回数据观察。

`preflight_local_workspace_peer_target` 每次重走这条链，直接消费原 shared Request。codec validate 后核 wire 的 destination instance/export id/export generation/interface；不将 export generation cast 成 ObjectRef。再按原 operation mask 与 ledger `authorize_recorded` 核 Own/Start 的标量形状及原 policy digest。BorrowCopy 推导临时 receiver InvocationRequest 的 attachment count，没有分配对象、保留引用、创建 Invocation 或入队。

函数返回本地目标和 policy 数据。原 Request 没有完整 target advertisement 的 provider/policy 字段，本 API 不新增这些 wire 字段。machine epoch/channel generation/source/sequence 与 origin 仍须由当前 protected ingress 验证；函数不把 foreign ReceivedCallerIdentity 变成本地 SealedCaller。source budget、Call/Audit 和 deadline 保留原命名空间，不提供本地付款、重放或 timer 权。Native peer Start 继续返回 OperationDenied。

## 实际控制

两个新 host 测试使用显式 synthetic SYSTEM source/Ready ledger，接实际 boot draft、staged provider table、原 registry seal/PublicationPermit 和 boot Start publication commit。Package 正控消费原两条 Package policy rules，实际请求为 DescribeCatalog/Output8192/RW Borrow 形状；Raw 只安装 DescribeCapacity 的 NoBulk 机制 rule，不代表实际九 operation policy 或 SYSTEM9/NORMAL4 producer。

正控及错误 destination 四字段、旧 export generation、极端 operation、错误 descriptor count 前后核原 ledger health/sequence、HandleTable snapshot、Endpoint stamp/route、WaitSource readiness，queue 保持空。第二控制执行 Ready 撤回、Start sequence 漂移、source 缺失、Unhealthy、真实 Restrict/Close canonical handle 与 provider_died 后拒绝；旧查询观察不能救回这些 owner。

| 门 | 实际结果 |
|---|---|
| 最终 Request API 两项定向控制 | RC0，2 passed / 0 failed |
| M1 host lib suite | RC0，1233 passed / 0 failed / 原4 ignored |
| 默认 host lib suite | RC0，1089 passed / 0 failed / 原4 ignored |
| JSON RV64 formal-m1+c4 release lib | RC0，fresh=false，build-finished success |
| export-generation 门单因素控制 | 仅关闭一个拒绝子条件，RC101，0 passed / 1 failed |

反例保留同一完整测试模块及其它667个输入，只把 `export_generation != current` 的子条件加 `&& false`；旧 incarnation 实际假接受。它是同最终源码的门控制，不是历史 parent 功能红。早期两份编译错误、一次普通 declare_exit 被 BootRoot 原规则拒绝的 fixture 失败及旧 advertisement API 的绿色配方均独立保留；最终 Request API 证据只使用 preflight5/final 与该单因素控制。

## 证据与资源边界

[冻结归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b3-peer-target-eligibility.tar.xz)保存各组668-file source、实际 argv/env/RC/stdout/stderr、host binary、RV64 rlib/rmeta及独立 review。`logs/final-source-checks.json` 核 parent/current/final、其余666输入、preflight5/final全等和单因素源码；ledger生产部分与parent全等，product修改位于原 ProductionRuntime aggregate。RV64 rlib23350622 bytes，SHA-256 `f2c25756385925d5bd0f34cf7d5f85b93b9cb83901b7595a344030f477471c8c`。

独立 review 直接执行最终 binary 的两个新控制及原 advertisement/Ready 两项控制，4项各自 RC0/1 passed；同一 rejoin 测试在单因素 binary 上 RC101/1 failed。24项输入/binary 绑定核对通过，不计为产品测试。冻结 review 原39文件/3180371 bytes，复制前后与保全副本逐项 mode/bytes/SHA全等；报告7498 bytes，SHA-256 `856982f96ce447b4087707b11dc5491728e318e2e0cf0459bfdee54b82c224ef`。review无确认 blocker，保留 synthetic source、Raw单项机制及未接 Wired consumer 的范围。

归档54818560 bytes，SHA-256 `053977f07ce017cf9a5cf5e0b96a43107068fe1c74f744dcb6f7a1af69f61348`；5445个 payload 文件与4693个去重 hardlinks 的实际 member bytes/hash/mode 全部核验。manifest SHA-256 `c3513f4582e152a6fbf29cbd4db45341126e1cc548c7f1869ba260c3857d0a1e`。归档后只删除专属 `/tmp/scriptos-b3-peer-target-eligibility-target-20261007` 的723文件/798082976 logical bytes；证据与target无inode交集，删除后保全证据逐项未变。实际 archive/cleanup 回执分别在 `/tmp/scriptos-b3-peer-target-eligibility-{final-archive,cleanup}-20261007.json`。

没有新增持久字段、registry、proxy Process 或 pending table。Native 广告链使用共同 helper，但 per-request helper 尚待真实 Wired ingress 消费；库编译不代表该路径的 Native trap 执行。commit/push/exact remote 的实际回执在冻结归档之外保留。

protected current pair/authenticated origin、sequence/replay、receiver live Borrow custody/copy/Buffer/Reply mint、本地 deadline、独立 Audit/budget/Invocation/terminal、cancel/ack/unknown/death/D90、真实两 kernel RPC、完整 ELF/stack/resource freeze及guest/M1继续原3.1。
