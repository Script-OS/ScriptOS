# Power / shutdown 审计证据

源码基线 `d1445c956776fb10c78f0e7d5ff6e81f5f345adf`。这是静态审计记录，没有新的实现、关机验收或 host 测试通过结果。

- `inventory.json`：30个输入、生产路径、Cargo target/cfg 与5项相邻 helper/codec 测试声明。声明未运行；限定范围内直接 machine-power 机制声明为0。
- `baseline.json`：本轮最初31个输入及并行 tracked 文档摘要，包含捕获时间；它不是并行设计最终快照。
- `inputs.json`：发布前物理输入与 Git 基线 SHA、相对初始捕获的变化。源码与 Cargo 输入须保持基线，文档可以由并行工作推进。
- `source-slices.json`：有界物理源码，每行保留原字符串及一基行号；原文件 SHA 与行范围一起记录。JSON 转义避免为编号空行引入额外空白。
- `context/` 与 `context-index.json`：D136/D138、关机正文和既有 C5 proposal/design/tasks 的字节快照。标注原路径、捕获时间、工作 SHA、Git 状态与初始 SHA。快照是本轮审查的设计输入，不另立规范权威；未提交的原文不混入审计提交。
- `validation/`：OpenSpec strict、24行唯一性、本地链接、实现无 diff 的检查输出。没有 Cargo、signer 或 guest 命令。
- `manifest.json`：证据文件的字节数与 SHA，支持只读复核。

inventory 对 bootstrap trap 与 guest 内核 classifier 的描述只是各自局部结论。报告 P03–P05 继续追踪实际 `boot_kernel_trap_handle`，以真实 HS 路由判断未知扩展拒绝；不以 bootstrap halt 或 classifier 测试替代运行期 SRST 证据。

既有 C5 orderly-shutdown 已覆盖正式协议缺口，本轮没有重复立项。D138 最小保证已确认，精确停止依赖、wire、资源和故障出口仍在设计；生产 apply 未开。没有新 Cargo 缓存需要清理。
