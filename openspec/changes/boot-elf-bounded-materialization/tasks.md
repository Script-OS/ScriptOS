## 1. 原 producer 内修复（PROPOSED；未实施）

- [ ] 1.1 重读共同模板、root/kernel追加mapping和shared/bundle ceilings，确认唯一几何事实与必要总量上限。
- [ ] 1.2 在大块 allocation 前验证全部LOAD及最终mapping数量，按现有policy预留角色。
- [ ] 1.3 checked累计规范化source与root startup page，拒绝超过现有上限或usize/地址溢出的输入。
- [ ] 1.4 以有限allocator计数和合法/超量fixtures验证早拒绝，核实际合法产物bytes/digest保持一致，清理自有缓存。
- [ ] 1.5 回填strict与原始证据；不得由host修复代签完整签名链、QEMU或登录/shell/app/deps。
