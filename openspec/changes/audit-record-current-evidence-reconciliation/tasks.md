## Apply 前审查

- [x] 1.1 核对 record 文档、Native v10.0/v9.1、实际 formal Drain/Wait、tasks 2.7/2.8 与原 C4 出口，确认当前说明与有日期历史的边界，以及与 Native uaccess 同步项的修改范围不重叠；证据见 [evidence.md](evidence.md)。

## 实施与验证

- [x] 2.1 仅同步 record 文档开头和交付验收末段的当前状态、历史范围及证据引用；保留全部字段布局、校验、身份和事务规则，不修改代码、ABI、预算或历史 task 勾选。
- [x] 2.2 复核引用可达、当前 ABI 继承正确、引用证据类别准确，并比较修改前后规范字段/校验条款；执行本项和 umbrella 的 OpenSpec strict 检查。验证结果见 [evidence.md](evidence.md)。
- [x] 2.3 更新本项实施记录；保持 C5 apply、durable/self-accounting 与登录/shell/普通 `/app`/`/deps` 门独立，不由文档同步宣布完成。
