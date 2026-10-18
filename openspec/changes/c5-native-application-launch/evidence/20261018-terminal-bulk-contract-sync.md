# Terminal bulk contract：两处规范措辞同步

本片 `ORDINARY-TERMINAL-BULK-CONTRACT-SYNC-01` 的 base 是
`4b5b7d86361d45e2b78705227e7b872c4a928aac`。上片已实现 terminal-only execution/VM
机制并同步 startup-and-exit §D90。后续设计定向读取发现，IPC 与 AS Memory 的旧段落仍把
旧三入口、第三方 current 拒绝表述为全局排他，遗漏了新机制的受限例外。这是上片规范
同步漏项，不是新观测到的产品运行失败。

## 两处改动

- IPC 执行可见性段把“第三方一律拒绝”限定到普通 Current，把原 quiescent 的双方 inactive
  条件保留，并链接 startup D90 的 terminal-only 合同。
- AS Memory §2.10.3 第2项去掉“有且仅有三种”的全局排他表述，限定普通 Current 的构造与
  拒绝条件，另链接同一 D90 例外。

新机制仍只允许 actual 第三方 current且两参与 AS inactive，或 current Live peer的 exact
单 hart与另一侧 exact 已终止 target Frozen/active0。普通 Current仍拒Frozen、不能借此发布
新bulk映射。原双AS lease、逐页PTE/RP/custody、逆序abort/shootdown及wake提交顺序不变。
原IPC provider-death分阶段第3步仍是实际quiescent driver，此段及其全局inactive门未改；
没有新 IPC coordinator、survivor-wake caller或SMP验收。完整新机制规范继续以已有
[startup D90](../../../../docs/architecture/execution/startup-and-exit.md)为引用目标，不复制第二份协议。

## 验证与证据边界

仅两段局部替换，原前缀/后缀按精确bytes/SHA核对；原code713公开输入逐项前后精等，
现有六份权威（含上片startup新段）、ABI22/profile/所有容量与checker保持。没有重跑Cargo、
producer或执行测试，也未新建编译缓存。上片实际完整Host/Source/Native13/双Kernel55及成本
只作为既有同源记录，见[机制实施证据](20261018-ordinary-terminal-bulk-execution.md)，不称本片新build。
本片门为完整relative links、两个OpenSpec strict、diff、exact CAS与Git tree范围核验。

| 收据 | bytes | SHA256 |
| --- | ---: | --- |
| before-and-normative-proposal-v1.json | 122905 | 92c7d04eca929b00eaea6456f652f201d4e1d73709627bdc60670d75494d0355 |
| normative-proposal-v1.patch | 5725 | 4245fa91d4c6d8f1744b2df28a21849cb1e35d2141ec25477e11d2ceadee1421 |
| task-registration-proposal-v1.json | 808 | b1d99d6fdb2428ce8cc58c1a752ecd7da33ed57bb738abf1b1b5eb77214134a9 |
| source-and-authority-after-v1.json | 121293 | 000dcd9c9dc0f0398b35597b9dc7a231a8935793ff0dff9f5c4d2c175eac2146 |

证据目录 `target/evidence/m1-20261018/terminal-bulk-contract-sync-v1/` 保留两段old/new、
完整expected及登记/最终CAS提案。Root只写两规范和本note/handoff；review owner仅登记并关闭
本DocSync子项、追加三份原审查账本。本片单独commit/正常push。

healthy single-target progress、owner/client终态责任、真正progress-sequence、survivor wakes、
Device/真实HS-HiveBase/PLIC/DMA、full DeathJournal先收→exact ACK/持久consume/typedClose、
Unhealthy+Pending尾、原第7/8/F1/F2/Guest/M1均继续开放。见[handoff](../handoff-20261017.md)。
