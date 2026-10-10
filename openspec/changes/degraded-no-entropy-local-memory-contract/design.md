## Target invariant

同一个原 runtime mutation gate 负责本地内存、view 与 resident/PTE 提交。确定性本地事务依靠既有 owner/generation、StartFact、Ready MM/Endpoint、MemoryControl、原 journal、布局及额度权限；FaultReply 依靠 approved Entropy 首次 CryptoReady 后安装的 secret MAC key。两者的相位独立。

无熵可用性限已驻留或显式 CommitResident 范围。它不承诺需求分页、reserved stack 的增长或未来任意普通应用可用。未 arm 的实际 fault 不等待 Entropy、不产生 Pending/FaultContext/reply，走原 formal terminal 与 D90/HS containment。当前 formal Ordinary 是 generation 内 BootRoot 路由，未来 User/System F3 仍开放。

## Current implementation evidence

实施前的完整公开源码库存确认 `fault.rs` 有14处 `armed_key` 消费检查：10处覆盖 initial ServicePager publication、boot pager activation、anonymous Reserve/publication、generic view install/revalidation/revoke/commit、后续 Thread binding；4处位于真实 fault capture、FaultContext MAC、authenticate 与 `reply_fault_authorized`。view token 绑定 exact owner、epoch、mode、range、record/current-view digest及D130 reservation，不消费 key bytes。

进一步完整核读 production op7 → Preserve Committed → `materialize_committed_preserve_range`，发现原路径只把 initialized HS backing 绑定到 resident authority，未安装 PTE。原 anonymous PTE 只有 authenticated FaultReply caller。删除10个key检查本身不能兑现可直接使用的显式驻留范围，因此本 change 必须同时闭合现有 CommitResident。

逐页安装补齐后，原MM仍只在Fault Installed时增加resident，成功Commit没有对应加法，后续exact Decommit退款可能触及boot baseline。该周边账务必须在同一闭环修正。这是源码已确认的计费缺口，不是对Native59公开失败PC的实际错误归因。

## Design

### 本地事务和发布

移除10处非认证门；4处真实捕获/MAC门原样保留。BootWired初始前缀、启动seal及resident attachment不回写，禁止动态revoke。原Ready MM组合授权的匿名publication可以在未arm时激活ServicePager route与exact Thread。`dispatchable`表示route绑定，不是key或CryptoReady证明；实际捕获另查key。

Reserve仍先占原runtime/view槽，再执行HS Prepare/Commit；Prepared view不可公开、fault或D130观察。错owner、代际、布局、guard、RW/NX、额度或freeze按照原拒绝/cleanup，HS不确定时保留原事务。没有替代key、第二套dispatcher或新请求身份。

### 显式CommitResident

原Preserve Committed范围按原journal的caller StartFact和完整page range推进，不取driving MM的StartFact。每页先由原selector核当前Active control、ledger和live caller，再进行exact HS Materialize并绑定initialized backing。绑定消费短生命projection后，在同一gate重新观察原journal/page，并核生命周期原AnonymousReserved slot、live AS、Idle mutation、Published Reserved view和D130 reservation。

复用resident原claims/private-owner/attachment/authorization-epoch门及VM原retained leaf：先prepare双方，失败释放短预留、保留原retained容量和backing；成功后commit resident attachment、RW/NX PTE及原exact-hart translation closure。只有全部页闭合才返回原Success。

已安装重放必须核exact page identity、HS workspace、原mapping/view epoch/charge owner、唯一private attachment及VM唯一leaf、完整GPA/PTE与U/R/W/NX/A/D。重放不再次zero、charge或推进install epoch。某页失败保留原Committed journal、已安装前缀和剩余retained容量，重试补齐，不退款或重新Prepare。

MM Prepare沿原Preserve usage预留完整resident demand；只有同一operation的canonical全范围Committed成功才checked-add range页数并发布actual resident。未知、部分失败和Abort不声称全范围成功，exact replay在计费前返回。原pending Commit禁止新的Decommit准入；Decommit仍只在原exact终态按实际关闭attachment退款一次，并保留boot baseline。匿名Fault Installed只确认原Reserve身份，不另收费：kernel source selector要求当前Committed Preserve，既可能重放已装PTE，也可能在MM提交未知时安装该range尚未完成的页，均由原range额度及最终终态计费。pending Decommit先由原journal恢复，未闭合时不继续本地install准备；不增加页bitmap或第二账本。

### 与pending fault及退出的关系

显式安装不消费任何FaultWait。如果同一页已有捕获/交付的pending fault，后续FaultReply仍须通过原pager、secret MAC、delivered、mapping epoch及current phase检查，再核同一installed事实；只完成一次原terminal/wake，不重复安装。没有从显式事务制造FaultContext或reply capability。

D90冻结先赢则不再发布PTE；arm也不能恢复已冻结caller。部分安装和未安装容量仍由原Committed journal、runtime reservation、retained leaf和resident source持有，原Decommit/Release与D130 detach/scrub/recycle闭合这些资源。Native ABI和HS wire不新增字段。

## Authority

更新唯一现有D130-G决策与memory-service正文，明确route/本地事务和捕获/认证的独立边界。该范围不修改其它agent正在整理的kernel文档，也不代签普通launch、Namespace、C5 2.1h或M1。

## Validation

Host验证未arm Reserve/Commit/publication/逐页resident PTE、部分失败精确重试、guard空洞、权限漂移拒绝、freeze与arm的竞争、pending fault仍认证且只terminal一次；保留完整原kernel suite的owner/layout/quota/HS未知/Abort/Release/D130/armed正向与拒绝控制。

MM定向验证Prepare/unknown/Abort保留actual、全范围成功及恢复计费一次、满quota下pending fault不重复charge、直接成功Commit后exact Decommit退款与重放、boot baseline拒绝和长循环原journal/Invocation资源闭包。

Native沿原完整producer、Entry、kernel/HS/resource预算验证真实ELF。独立无熵Guest必须绑定当前实际签名输入、公开Ready和provider/state/key-command事实，不能用QEMU argv或无marker推定CryptoReady状态。normal strict first/restart与同盘NoChange继续按原gate分别执行。Host、Native、Guest及M1的接受范围逐层记录。
