# G1/D4/F3领取顺序环：有限文档修复

## 原问题与修正

原G1 plan要求D4/F3先完成，D4要求实际shell StartCommit→ControllerReady→attach及登录/命令/exit/relogin，F3也要求普通shell；总handoff又把G1排在D4/F3共同验收之后。各plan要求前置满足再领取，导致同一真实shell consumer没有合法实施窗口。

修正原G1、D4、F3的slice表与总handoff：C4/F1/F2/E2/E3机制接口及D3 admission出口具备后，最小原shell consumer和真实激活/普通User launch同批实现，由同一真实shell联合验收，各自全部门分别满足后才关闭各自切片。总机制出口图同步表示三者同一consumer。原A4/B4、normal支持Ready、两侧Audit cut、trusted seat、认证/admission、namespace/env/stdio、ControllerReady、D90和exit/relogin合同保持。

初始machine批准包足以提供首shell，不要求先实现用户Promote。修复不增加第二shell、probe或owner，不跳过认证或ControllerReady。本项没有执行Rust、guest或真实登录，G1/D4/F3 runtime仍未交付。

## 输入与验证

独立reviewer先提出P2交接债务；Luna在只读候选目录 `/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1/shell-handoff-cycle-candidate-v1` 保留六份原文、before/after SHA256/mode、报告与patch候选。Root核原合同后只采纳必要的文档修正，并同步D4/F3和机制出口图。

| 原文 | SHA256 |
|---|---|
| 总handoff | `2631e4ce9d9b46288b1dc223c23459431d8816f2496568fd12a6dc28efe3abac` |
| G1 plan | `51b31ae9b06173ab0a294bd83340fbbb6faf1eff2b8edd875b261317194e8cd1` |
| D4 plan | `3f1568d6c051e0b9cbc50d3fe16b018b688b605ea1e839bb2b21be4f3d2e4a20` |
| F3所属plan | `cc4c891bac993d973ed450cf66e3f8083ee87599091b0de0c3d010c51e9e9426` |

文档验收使用原四个change的 `openspec validate --strict` 和限定owned files的 `git diff --check`；不以文档通过代签任何真实consumer。
