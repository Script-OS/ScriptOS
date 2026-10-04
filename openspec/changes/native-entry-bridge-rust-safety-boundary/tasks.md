## 1. 最小 Native bridge 合同闭环

- [ ] 1.1 核原 entry 宏、unsafe raw parser、safe borrowed parser和13个宏消费者；明确首次入口与Rust直接调用的不同前提，保全仅编译见证。
- [ ] 1.2 在原 bridge 表达 StartupData 地址、初始化、不可变/可读寿命及首次入口合同，保持原symbol/C ABI/register wire；不增实体、状态表、safe转发或兼容入口。
- [ ] 1.3 定向验证safe直接调用和safe函数指针被拒绝、承担合同的合法路径及真实宏消费者通过目标构建；保留原parser/entry回归，按受影响范围核合法Native consumer。
- [ ] 1.4 完成OpenSpec strict、实际证据与专属产物清理；区分metadata/目标构建/guest，不代签普通登录、shell或 `/app` `/deps`。
