## 1. 提交后判定

- [x] 1.1 固定外部观察位置及 exact-root/generation 集合判定，证明位于 Ready 提交后；不得使用入口计数替代。
- [x] 1.2 编写 harness 正反自测，覆盖拒绝、重复、错代、最后根未提交和提交后死亡（15 项通过）。
- [x] 1.3 纳入可复现 C4 harness；动态解析 exact ELF 符号、隔离资源、归档完整命令/输入身份/RC/原始日志（每轮冻结脚本；只读硬件断点；私有 PID/监听端口）。

## 2. 验收矩阵

- [x] 2.1 对同一最终签名链运行新盘与同盘重启，证明十一根提交、PM-first、CryptoReady、RecoverOpen 和 preparation Head/内容幂等。
- [x] 2.2 逐项建立 tasks 5.8 覆盖表，独立核验 Package/Identity/Credential/assembler 死亡、PM 丢失、D90/D130 与 Audit 终止预留；缺少直接证据的项保持未完成。
- [x] 2.3 归档坏签名与持久损坏等原始日志，替换易失 `/tmp` 引用；保留所有失败轮，不合并不同输入为同一成功运行。
- [x] 2.4 据新证据校正 umbrella 5.2–5.9 完成判定和证据等级；不宣称长期任务 VERIFIED、C5 或 M1 完成。
- [x] 2.5 补实际已用 raw 持久容量不足的 commit/admission 负例，断言无截断、没有伪 durable success，保持 pending/unknown 原语义；单对象尺寸、history/MM/staging 上限分别记录（原 COW/Flush/remount corpus 45 次 256 KiB Put 后耗尽；Vec 持久图，不代替 Block IPC）。
- [x] 2.6 对同一签名输入分别保存离线 Open、首次 runtime RecoverOpen、同盘重启及消费者 no-user/normal preparation 直接观察；不能把 source 推断、盘哈希或不同轮日志拼成同链证据。

完成判定（2026-10-03）：见 [C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。本 change 的窗口完成不授予长期 VERIFIED 或 C5 apply。
