## 438. 5.7 勾选＋设计文档同步（2026-10-02）

5.7 判定勾选：任务措辞要求「记录」三态恢复与各项证据——§437 已完整记录（含两级证据分级；△ 项均为 fail-closed 架构蕴含，且 §271 曾在旧输入直测 persisted RecoverOpen），满足验收标准；完成记录写入 tasks.md 5.7 行下（含全部身份、盘 sha 三态、证据分级、诊断静态备注、「未声明普通用户执行」）。剩 5.1–5.6/5.8/5.9 八项。

设计文档同步（glm-5.3 coder，我逐 diff 复核）：runtime-memory-admission-design.md +两节（Preserve-Commit 急切物化契约含 journal-caller target 与无页数上限；stval 页基对齐）；c4-implementation-design.md +一段（WriteObjectChunk 附件 custody-matched RW 四处同步，引 §161/:7565 block 先例）；docs/architecture/kernel/time-and-entropy.md §2.23.8 +一句（等待轮时间性错误归约 SourceDeadline）。每处 ≤20 行、注「2026-10-02 实证修订」、附 decision-review 依据与 host 测试名（coder 逐一源码核实）。归档判断合理（物化/stval→内存准入设计；RW→c4 存储中转段；等待语义→时间与熵架构文档），未新建文件。

**遗留决策点（不阻塞，需用户/openspec 裁定）**：§410 授权的仿真缩放常量（窗口 ×100000、launch 12000s）现内嵌于当前签名链 profile `3912a243`；真机验收口径若需原窗口，最终代需以原常量重签（一次重编链），或确认加宽常量随代定稿。5.6 勾选前须对此裁定并对当前链跑完整 verify-formal-abi.sh 门（当前仅语义门过）。5.1–5.9 其余项不变。

