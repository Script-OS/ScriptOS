## 1. 无熵降级本地内存契约

- [x] 1.1 完整审计 armed_key 在匿名Reserve、view token、Commit、publication、fault dispatch和cleanup路径承担的不变量，回查BootWired/ServicePager、D130及Native ABI，固定最小边界。
- [x] 1.2 在已有无熵降级目标下明确可用对象类别及owner/generation、ledger、范围、RW/NX、guard、quota与失败语义；涉及新决策先更新唯一权威和ADR。
- [x] 1.3 实现最小闭环及定向回归，验证合法keyless本地内存、CryptoReady后原路径、错身份/布局/额度拒绝，以及失败/重试、原transaction资源闭包和显式Commit/PTE对应的MM resident计费与exact Decommit退款。
- [x] 1.4 验证secure fault/install与安全熵消费者未CryptoReady时仍拒绝；没有替代key、虚假状态或新请求身份。
- [x] 1.5 用独立签名输入验证熵源不可用下的本地内存consumer与所需启动窗口，分开Host/formal/Guest证据，不能用候选文档或静态检查签定C4/C5/M1。

审计来源：2026-10-10 reviewer v179及公开源码库存。已有C4 runtime acceptance、C5 trusted activation、Entropy rejection分类和boot memory import profile文档change均没有承接此契约冲突。五项有限契约现按[验收边界](evidence.md)闭合。

reviewer v180 已确认 preflight、HS Committed 后 publication、boot pager activation、ServicePager bind 与真正 FaultReply MAC 的多处边界，见[当前影响范围](design.md)。完整审计已覆盖这些检查及原exact cleanup；本次实施同时闭合显式resident/PTE和MM计费。

Host、Native、无熵Guest通过与正常Guest失败窗口分别记录在[验收边界](evidence.md)。MM计费缺口由1.3闭合，1.5只接受独立无熵本地consumer和九Ready窗口；正常strict first/restart、NoChange与C5/M1按各自原门继续开放。
