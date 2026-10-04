## 1. 最小旧效应撤销闭环（已完成，2026-10-04）

- [x] 1.1 核已有条目替换、load_pkg覆盖、旧注册owner、L-Raise和remove_entry，保全成功/失败旧键遗留及同p键控制证据，区分VERIFY/F1和NORMAL/formal消费者。
- [x] 1.2 在原owner覆盖旧p键记录前保全并撤销旧注册效应，再建立新条目；不新增owner/registry/ABI，保持相同revision不自动重试及无关条目边界。
- [x] 1.3 复验换p键成功、替换失败、新键回滚、后续移除、同p键和不自动重试；与合法同图冷装配的活跃键集合对照，不把错误现状断言留作修复PASS。
- [x] 1.4 完成适用RV64构建、定向宿主回归与OpenSpec strict；记录原VERIFY guest因独立boot重叠未能执行的边界并清理专属产物。
