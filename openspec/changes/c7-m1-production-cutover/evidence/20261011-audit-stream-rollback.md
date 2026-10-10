# 原 AuditStream 启动回滚

状态：独立 v216 接受有限修复，Host/RV64 原门与缓存清理保全完成。仅对应 C7 task 2.1，完整 C7/F1/F2/M1 开放。

## 实施边界

原 `preflight_complete_initial_handle_cleanup` 增加同一 `InvocationArena` 入参，
producer prepared abort、BootStaged abort、producer discard 三个原入口均传入该 owner。
AuditStream 复用原 `preflight_audit_unpublished_return`：只接受 exact Minted/Prepared，
Active、旧 generation 和已归还观察拒绝。保留整图 preflight-before-mutation、
原 discard 的第二次 typed 检查、逆序 return 和 BootObjectRouter 的 AuditStream release。
没有增加 owner registry，也没有修改 ABI、machine profile 或生产资源预算。

测试扩展原 authenticated synthetic M1-local NORMAL4 Host fixture：Audit index2/role3
的 signed plan 增加原 328 页 spool 和 exact AuditStream intent，原 policy 绑定同一
plan digest/index；后续 root3 的 peer producer 在第二 pass 执行。旧 fixture 的 opt-in
保持关闭。新增 test-policy resident512 与 Host import32/resident388 仅容纳这份 fixture；
不是生产 SYSTEM9 source，也不证明 Guest 或 M1 运行。

## 原 producer 与 owner 证据

| 测试 | 观察 |
| --- | --- |
| mint 后后续失败 | 原 spool resident/launch draft 完成后，root2 实际 mint；root3 peer 因 EndpointArena0 耗尽失败。原全组 discard 成功，MM 两个 owner 回到 Vacant，stream 旧 generation 失效；再次原 mint 得 generation2，证明不是 mint 前失败。 |
| 全组 Prepared abort | 原 producer set 成功，stream 为 Minted；abort 返回全部初始观察，第二次 abort WrongPhase；原 remint 只推进一次 generation。 |
| BootStaged abort | 原全组 staging 和 resident receipt 提交后，stream 为 Prepared；abort 清空四个原 table，第二次拒绝不改 snapshot；旧观察失效，remint 只推进一次。 |
| stale 拒绝 | 原 arena release 已 Prepared 的 stream，journal/table 仍持旧观察；完整 abort 在 typed stream 检查拒绝。journal、table、LA usage、process/thread/AS、typed owner stamp/return、peer return 和 ledger 观察全部不变。 |
| Active 拒绝 | 原 lifecycle 先提交 PM，再用其 pinned permit 提交 Audit 并产生真实 StartFact，InvocationAuthority 原 activation 创建 source。外层 abort 先因已消费 permit 拒绝；直接调用同一完整 cleanup helper 明确得到 StaleHandle，全图及 Wait source 观察不变。 |

三个正向测试继续执行原 `rollback_published_pages`，各归还 13 个 object、356 页，
ledger 回到 InventoryBound。两个拒绝测试保留其被拒绝 journal，只证明零修改；
不声称对外部撤销观察或已启动 root 完成 page/D90 回收。Active 是原 Host lifecycle
component 生成的 StartFact，不代签整代 dependency/Ready 及 Guest 启动。

## 同源 Host / RV64

固定原 nightly-2026-07-20、offline/locked、jobs2、incremental0、Host stack32MiB。
formal-m1 **1271/0/4**，default **1106/0/4**，合计 **2377/0/8**；五个新增用例
仅在 formal-m1 的 c4-memory-import cfg 中执行。原 Host v2 receipt 251369 bytes /
`daa9476b5e1b420030c2059301e54ae9486c31cce50b236e96a1a499493ce9ab`。
Root host reader 完整核 931 facts / 631746541 bytes，receipt 328178 bytes /
`c8c8f1a6aa34dfda54b7ce1588b8a57cf3566009699c20181a1cacb6332ca30b`。

Host v2 / Native67 / 原 static gates 共用 **649 文件** inventory，canonical SHA-256
`f7e833e35353d720767c86974832f91a37b6f29ec3bbfddaef04cc7bbd35a9d0`。

| 源码 | bytes | SHA-256 |
| --- | ---: | --- |
| boot_materializer.rs | 507428 | 418cbd7c2e5064cad4f48f26b1254f20e4c1e1f9dcaaec65002c695c37fa0f2b |
| boot_materializer_audit_tests.rs | 21575 | d33f99347d15feec53dbea48a06b76dfb566f26ccc2bf212933407c6bf9818c0 |
| formal_bootstrap_tests.rs | 49778 | f16564bde3ca067112d3a4dd7038f19530080dc16f7e0d7360c8650567e8dec2 |
| boot_generation.rs | 941520 | 940c0428895f35171b3955e8ad74866b5c4a1dc6c1afafbd9c9ed8876b92756c |

Native67 原 signed producer RC0/source_stable，185.617935秒，20 calls、17 actual
compiler binary bindings、39 post-ELF inputs 和原 13 Native Stack/SP proof 通过。
原目录 `/tmp/scriptos-native67-artifacts-20261011`；Root full reader 1109 facts，
receipt 379751 bytes / `ccfcc834e7ba7fc1bc7440f8caae89ccd5e51d316cf3d95d965c63013d7b0681`。
两侧 kernel 各 53 静态门、各 frame16 restore-prefix 拒绝和 HS13 tests 通过；
原 kernel stack65536、IPC limit507904 与 Native/profile limits 未提高。
static reader 720 facts，receipt 231763 bytes /
`55bafe81a1297784507544498d729da51634279bad90445a0f5d7532e842b484`。

## 失败记录、保全与磁盘

Host v1 编译成功，fixture 错选 import4，在 reserve_root_capacity 前由原
import_stream_sizes 拒绝 CapacityExceeded；随后 live owner Drop 在 unwinding 中二次
panic，原 runner RC1/无 test summary/无 terminal receipt。v2 使用预定 import32，
在 setup 即保持 linear owner 的 ManuallyDrop custody；没有放宽产品检查。
v1 原 compiler/日志/runner 冻结，142 个输出保存在 failure-retention-v2；该 reader 的
v1 因错误寻找日志中的函数名失败，v2 改核原 file:line，二者均保留、不重跑。

Host 两次 attempt 共 301 retained 输出，加 Native67 原目录 366 文件，合计
667 文件 / 632829199 bytes，在清理前完整核验。外部只存 metadata：
`/Users/lordcasser/workspace/scriptos-evidence/c7-audit-stream-rollback-20261011-v1`。
initial-metadata tar 为 89 members / 2753694 metadata bytes，492423 bytes /
`d07955a36f97f94e0719e53248a83e8f5158b51ee7eee70cc72627546ba70b02`；完整 member
byte/hash/mode、gzip CRC/EOF 与 tar 零尾验证通过。外部不复制源码、工具、compiler
diagnostics、SOURCE/raw、ELF 或库 body。独立 v215 draft receipt 和 v216 Host readback
分别原样 paired copy；初始 archive/manifest 保持 immutable。

独立 v216 结论 `ACCEPT_FINITE_C7_2_1_AUDIT_STREAM_TYPED_ROLLBACK`。原三份
metadata 位于 `target/evidence/root-c7-audit-stream-final-review-v216`，已 FD/O_NOFOLLOW
完整读取并原样 paired copy 到外部 `independent-review-v216`，新 final-retention 单独保存：

| 原件 | bytes | SHA-256 |
| --- | ---: | --- |
| receipt.json | 13643 | 75b46941f99bc27baa5c4d5396b70c79a0b6cf9e622525944eb289228e01d641 |
| host-readback.json | 470432 | 8d0998398889817ea6cc374ea4269eef48e50cdc66149d6ace9fda8efae633b1 |
| native-readback.json | 581718 | bd2b81f68797bc8bfac755cb8216d9aba08c3ac30ccb76cb20d205a1027d1141 |

Host 931 facts / 631746541 bytes，Native 1185 facts / 442685236 bytes 均经独立
双全读。五个 Cargo 产品路径的 SYSTEM/NORMAL 覆盖是原 producer 正常语义：每次
actual binding 对应当次原 retained product；12 个现存 cache 路径对应最后 call。
不声称旧 SYSTEM bytes 仍在被覆盖 cache。68 个原 projection host cache 也已实际读完。

在独立读取结束后，仅清理本轮 Host v1/v2 与 Native67 三个 owned Cargo cache，
3846 文件 / **2685777094 bytes**；667 原保留输出 pre/post 完整 byte/hash 不变，
共享 registry/git 与其他项目不动。cleanup receipt813642 bytes /
`ba74fb4d4c4eee3327fa667691ba4f656d2ddb120f4b74b2930fdb54c0348f93`。
新 post-cleanup reader 再核 667 文件 / 632829199 bytes，且三个 cache 路径均不存在；
receipt249255 bytes / `49f5352df6b6cb80fea6b092203d94ab98d4f43be9b7c3c01cbb856e6d885a9e`。
cleanup/source-binding/post-retention 三份 metadata 另作原样 paired 外部副本。准备阶段
误取 final receipt 的顶层 source_count 时停止，尚未写 cleaner；新 consumer 从原
Host source_count / Native same_source_count 取649并核三份canonical SHA，没有修改原收据。

本轮没有 Guest、首次普通 VU、登录/shell、/app、/deps 或完整 M1 验收。
