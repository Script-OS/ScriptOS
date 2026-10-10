# A1 闭合审计前缀独立复审（2026-10-05）

按 `c5-durable-audit-delivery` 的 A1、D136/D139 和 checkpoint wire 核对后，当前五个 Rust 文件的窗口机制没有剩余确认的阻断问题。初冻三组 host 1192 个唯一测试全部通过；随后仅针对 typed decoder 修正，独立副本中的 runtime C4 35 项再次通过，合计 1227 次执行、1192 个唯一身份。

两项实施细节已在原 A1 范围修正：成功解码须拒绝 `cut=0` 却有非零计数，最终增加 `delivered + withdrawn <= cut`；函数改名后，原正式栈门也须检查 `formal_handle_audit_stream`。没有新增重叠 change，本轮未修改生产或原 checkbox。实现提交为 `2c4ec4dc878404dadf79ea9736557f3f63719058`；[原实施收据](../../c5-durable-audit-delivery/evidence/20261005-a1-closed-prefix.md)与本轮[完整证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/a1-closed-prefix-review-20261005/manifest.json)分开保存。

## task/spec 逐项核对

| 项 | A1 合同 | 结论 |
|---|---|---|
| A01 | 最小窗口与来源 | 复用原唯一 stream，最大2048个 closure fact；不复制已 Drain 的 record，不新增 receipt handle、kernel digest 或第二 wait source。容量更小则按实际 capacity 取 ring 下标。 |
| A02 | 创建提交与耗尽 | 全部可失败预检、charge/source 预留在 Pending 写入前；next sequence 不 wrap。累计 outstanding 由 next/ack cut 推导，未 ack 的 position 不能被复用。 |
| A03 | 未 dispatch 撤回 | exact Reserved/Pending 才转 Withdrawn，释放原 invocation 资源；保留关闭事实参与前缀，但没有伪造 Terminal。 |
| A04 | D90 终态与 Drain | 原统一终态尾部转 TerminalUndelivered。Drain 保留 prepare/revalidate/current-user 656-byte copyout；成功后才转 Delivered 并 consume，失败仍保留 record/readiness。 |
| A05 | creation-order 空洞 | ReadProgress/Seal 从 ack cut 后顺序扫描，遇 Pending 或未交付 Terminal 停止/拒绝；后来完成、先 Drain 的记录不能跳过早洞。 |
| A06 | 唯一 seal | 只固定非空、已创建且已关闭前缀；同 cut 重放幂等，另一个 in-flight cut 拒绝。固定计数不随后续新事件变化。 |
| A07 | exact ack 与复用 | wrong generation 先拒绝；只清 exact seal 的 Delivered/Withdrawn positions。last exact ack 重放直接返回旧结果，不改新 seal 或新 ring occupant，不二次退款。 |
| A08 | owner 与 rights | 原 current Audit root、唯一初始 handle、live grant/revocation、Active generation、boot publication 与 StartFact 门全部保留。kernel 只接受该可信 owner 的持久断言，未把 Drain 当作 durable。 |
| A09 | typed ABI | 接口 revision/opset 为2，原 Drain=1 与 Wait 不变；新增2/3/4的模式、generation、cut、descriptor、deadline和附件形状由唯一 shared decoder 校验。没有旧协议兼容分支。 |
| A10 | 成功解码 | 初冻版接受不可能的 zero-cut/counts；修正后的 closed<=cut 与既有 capacity/in-flight 校验成立，新增负向控制经独立35项回归通过。 |
| A11 | 正式门依赖 | 新入口仍 inline(never)，实际路由为 AuditStream→新 handler→Drain/checkpoint。脚本只把原同一 root 改名，未删除门或提高预算。18,272-byte 栈结果来自实施方实际 ELF 日志，本轮未独立运行 RV64。 |
| A12 | 实测与范围 | kernel C4 1117、shared ABI filter40、runtime C4 35，及后置 runtime35全RC0；包含原 Invocation/Wait/Drain/D90与新空洞/ack测试。A2–A4、持续写入与普通登录/app/deps仍未由此签收。 |

## 字节来源与实际执行

初冻基线为 `5c7da218`：570个既有输入从 Git 复制，只有五个声明的 A1 WIP 覆盖相应文件。未采入其它生产 WIP；49条 literal include 引用全部有冻结输入。D136/D139、交接及接口文档含未提交工作树版本，清单逐条区分来源，未把它们声称为基线 Git 内容。Atlas 已有结构索引返回旧位置，本轮以物理冻结源码和 diff 为准。

三次 no-run 与三组串行 libtest 的每条命令前后570源哈希稳定。随后工作树 `trap.rs` 改为 canonical 修正版；后置测试使用另外570文件副本，只替换该文件，首次1192项收据未覆盖。最终四个 kernel/shared 初冻文件及后置 trap、verifier 单行修正均与 `2c4ec4dc` Git 字节对账。两个测试源树仍含基线 machine profile；本轮不是最终整代 profile 的同源构建。

实施方 ZIP 为1,118,775 bytes、14 members，SHA-256 `048dd8a301bdabf028c3c871401d74d0ad4c762ad4ad3f70dca8dda013e73406`，原文及原 ZIP 均保存。其普通默认-stack首次 abort、relative target 下 ELF 查找失败、旧栈 root unresolved、修正后实际栈门通过分别保留；这些不是本轮 Root 的1192/35执行。最终官方 gate 已过 exact profile、host/cross、ELF和栈门，仍因原 PID 808/800、raw HPA/GPA 624/610 返回1；未提高 baseline，未生成 signed raw 或运行新 guest。

本轮限定接受 A1 的 kernel window/typed wire。实际 raw durable batch/Head/ack consumer 由A2负责；A3负责数值压力、维护预留与持续运行。仅 Withdrawn 闭合而没有 Readable Terminal 的 checkpoint 触发已交接A2，不能依靠一次 Terminal 唤醒假定它已完成。原 tasks/phase 的设计投影不等同这些实施任务已完成。

首次归档读回器误把五条 baseline Git 哈希当成覆盖后的测试源哈希，断言失败后按已记录overlay校正；初版脚本、失败说明与修正后的读回保存，没有重跑产品测试。
