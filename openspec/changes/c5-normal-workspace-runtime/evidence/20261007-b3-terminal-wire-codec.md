# B3 原请求关联 terminal 数据

固定parent `3ee958d19fd438cd64ce98c1bf546c474d2a5a54`。只闭合3.1.11的数据codec/原typed decoder组合：Package2+Raw9，共11操作；13是descriptor words上限。沿shared原Request/result合同，264B header+最大65536B Output，最大65800B适配原frame背板。三个原Rust文件与一个新terminal模块，原665个其他构建输入保持，baseline668/final669。

`Terminal` 仅原InvocationResultEnvelope与borrowed output，没有队列、pending/lease/Process/Buffer owner。原48B result codec核transport/provider/delivery分层与零attachment，无handles。完整pair/export/sequence/interface/Call/Audit逐项echo；provider状态复用原Raw enum与原Package集中from_raw（原Reply decoder同用）。成功Output长度精确/有界；None/Input/失败无回传copy；Raw exactEOF零字节仍为Success，业务relation/payload内容继续原decoder。原typed Request的非零Buffer offset经原normalize helper后比较，只归一化该offset，不造envelope/handle，不改变原请求。

原Request的完整Input门保持；terminal只需要原immutable metadata，不要求新增长期65KiB Input保留。wire解析不会完成Invocation/TakeResult、恢复custody、退款、发Audit或ACK。实际receiver terminal+Borrow closure后copy、source one-winner、protected ingress、独立预算Audit/deadline、cancel/ACK/peer death/D90、actualWired与双kernel RPC仍开放。

## 根实际验证

最终default shared host v4 RC0，285 passed/0failed/0ignored。其中11项新增控制覆盖11操作typed正例、21字段关联漂移、transport/provider失败分层、unknown/非terminal/handles/delivery失败、actual长度/Input方向、最大65800B、Raw exactEOF0、业务scalar/local request漂移、reserved/nested result/畸形长度、失败输出不部分写、原nonzero offset/overflow与Input无需继续保留。测试句法合法handle不模拟实际HandleTable/mint/custody。

初次新test引用原constant的private re-export导致compile RC101，改用原public raw_store定义；日志与initial-owned源保留。v2数据API host RC0/283passed；API收束后v3 host284passed/1failed：新adapter对原scalar-only零descriptor请求误用可选descriptor encoder，原encoder明确返回None。修复为先核原typed canonical，零word保留原零array，非零word才消费原encoder；v3原源与回执保留，最终v4全通过。没有改原Raw encoder或原业务规则。

最终actual JSON RV64 shared+c4库RC0/fresh=false，669输入前后全等；此为新数据模块Native编译，不声称两个kernel实际RPC/guest。仅在独立mutant copy移除同一sequence比较分量，其他668文件全等，沿同一最终exact关联控制实际RC101/0passed/1failed，在offset32假接受触发断言；正例本测试在最终285 suite中通过。所有原stdout/stderr/argv/env、执行前runner副本与SHA、输入map/实际binary/rlib/rmeta保留。独立只读review接受同四Rust/current/final source/副本全等，实际读回Cargo JSON/host stdout、669输入、binary/rlib/rmeta及仅sequence mutant；24项绑定检查全部通过，这不是24项新增测试，review没有执行Cargo/Rustc/binary。冻结leaf17文件/141181 logical B，两round及本项复制前后/副本path、mode、bytes、SHA全等；报告4800B SHA-256 `5af34de87a858031627cdc21e5f96484c58f01e310e1a46c3236f66a4e24dc07`，8385B freeze SHA-256 `0cb3da1f798f9324c0d2edac305ab6d7f0440126479b5095ae6cf80838fd6ab8`。原终态owner进一步审计独立，未混本codec片。归档`20261007-b3-terminal-wire-codec.tar.xz`实际10968624B，SHA-256 `3cd61fb6c0d2ce0ec684602a12f49fe00aa5f8f86c593b9403c372524401ebcf`；2086 payload/1322 content+mode hardlinks逐实际member核对，manifest SHA-256 `25543d9110866a3c1861eab25de62ed784db4519aa93a66d428913c2befa47f7`。归档验证后仅删除本项target的169文件/160104518 logical B；与保全证据无inode重合，清理前后payload全等。冻结payload不再修改，cleanup回执在仓库外。OpenSpec strict已过，最终任务勾选后重核。
