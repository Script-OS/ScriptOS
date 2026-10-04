# B1/F1 独立复审证据

对应[Root 报告](../../20261005-m1-identity-contract-review.md)与[原 F1 交接](../../../../c5-native-application-launch/implementation-plan.md)。Git 基线 `7f0d6d1a7cddf5609c92f8c448c0dd691c1b83fc`，B1 发布 `c0d28054198c4f48c985821021df3fbdad603551`，唯一源码 overlay SHA256 `73c63b8e74641cf3710f7724004c3f27db3802a0f0ba111c44b3ba9f11f65bfb`。

归档 [inputs-and-results.tar.gz](inputs-and-results.tar.gz) 含 186 个普通文件，逻辑 14,706,789 bytes，压缩 2,521,073 bytes；SHA256 `61af117eb423732c76aef0372691743bfc7cdfdbfd79690f3791c7f06519874c`。完整成员清单和哈希在 [manifest.json](manifest.json)。包含 34 个审计基线输入、中间草稿、最终候选、86 个真实 shared 编译输入、原执行/list/test 输出、owner 两份测试日志、六项目任务清单、6 个发布文件、Git QA 与三个 strict 校验收据。归档不含测试二进制或 Cargo 编译残留。

Root 独立 default host 仅运行 boot_policy 11 项，11/11、RC0；222 是 listed harness 总数，211 未运行。boot-handoff 的 12/12 属于 owner 报告与复制日志，Root 没有独立执行 feature digest。六项目 33 个勾选是文档清单事实。中间草稿不是测试输入，agent 检索笔记不作完整调用图或逐命令重放证明。没有签名、QEMU、设备/source lease、普通服务、登录、shell 或 app/deps 验收。

在任意 checkout 中执行 `python3 verify.py` 可只读校验归档成员/哈希、34 个基线输入、86 个 host 输入、11 个实际结果、发布身份/路径、开放任务与三个 strict 收据；不会解包、执行源码或重跑测试。报告须保留当前相对路径。Scratch 在 `target/os-review-20261005/m1-identity-contract-review/`；必要输入已进归档，可清理本任务测试二进制与冻结副本，不删除其他 agent 的 target。
