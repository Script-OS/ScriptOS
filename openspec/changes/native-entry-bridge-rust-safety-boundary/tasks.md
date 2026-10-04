## 1. 最小 Native bridge 合同闭环（已实施）

- [x] 1.1 核原 entry 宏、unsafe raw parser、safe borrowed parser 和 13 个宏消费者；明确首次入口与 Rust 直接调用的不同前提，保全仅编译见证。
- [x] 1.2 在原 bridge 表达 StartupData 地址、初始化、不可变/可读寿命及首次入口合同，保持原 symbol/C ABI/register wire；不增实体、状态表、safe 转发或兼容入口。
- [x] 1.3 定向验证 safe 直接调用和 safe 函数指针被拒绝、承担合同的合法路径及真实宏消费者通过目标编译；保留原 parser/entry 回归，核两个实际 RV64 consumer 链接。
- [x] 1.4 完成 OpenSpec strict、实际证据与专属产物清理；区分 metadata/目标构建/guest，不代签普通登录、shell 或 `/app` `/deps`。
