# ScriptOS (SOS) 文档导航

> 本文件是 `docs/` 的入口与阅读顺序指引，不承载架构事实。权威架构手册入口见 [`architecture/index.md`](architecture/index.md)，具体语义由 `architecture/` 各章正文持有。

## 目录

| 目录 | 定位 |
|---|---|
| [`architecture/`](architecture/index.md) | **权威系统架构**：语义、边界、不变量和状态机 |
| [`interfaces/`](interfaces/index.md) | 已定量化 ABI、协议与持久化格式的精确规格 |
| [`platforms/`](platforms/riscv64/index.md) | riscv64、QEMU 与 HiveBase 的平台约束 |
| [`development/`](development/implementation-guidelines.md) | 实现纪律、构建、测试、调试、新增服务与接口变更 |
| [`operations/`](operations/installation-and-boot.md) | 使用、诊断与恢复手册 |
| [`roadmap/`](roadmap/plan.md) | 实现顺序与里程碑；不定义架构真相 |
| [`decisions/`](decisions/index.md) | ADR：记录决定、理由与取代关系，不复制完整系统语义 |
| [`reference/`](reference/glossary.md) | 术语、不变量、状态机、对象、错误码与实现状态索引 |

## 阅读顺序

1. [`architecture/index.md`](architecture/index.md) —— 权威架构入口（项目定位、章节地图、未决问题、维护规则）
2. [`roadmap/plan.md`](roadmap/plan.md) —— 实施计划（任务、状态、依赖、证据等级）
3. [`development/implementation-guidelines.md`](development/implementation-guidelines.md) —— 人类/AI 实现纪律
4. [`interfaces/kernel-abi/native-abi-v5.1.md`](interfaces/kernel-abi/native-abi-v5.1.md) —— VU 线级 ABI 定量规格；[`interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md`](interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md) —— HiveBase 首次进入 SoS 的机器状态；[`interfaces/kernel-abi/boot-resident-gateway-v1.1.md`](interfaces/kernel-abi/boot-resident-gateway-v1.1.md) —— formal resident私有wire

## 文档类型与权威关系

- `architecture/` 继承原 `docs/ARCHITECTURE.md` 的目标语义权威；`index.md` 只是入口，具体语义由章节正文持有。
- `interfaces/` 是精确编码的归属目录。只有明确标记为 versioned normative specification 的文件才固定数值；“待建”索引页不能被解释为已经作出默认决策。
- `roadmap/plan.md` 继承原 `docs/PLAN.md` 的实施任务权威；代码和 crate README 记录当前实现事实，但不能反向改写目标架构。
- `decisions/` 记录决定、理由和取代链。ADR 与架构正文必须原子更新，不接受二者长期冲突后再临时选择优先级。
