## 1. 最小初始化闭环（已完成，2026-10-04）

- [x] 1.1 重新核对普通create、identity fixture、镜像范围、allocator实际返回大小和Ready发布；区分loader/offset probe/restart的内容所有权并保全旧内容观察。
- [x] 1.2 在原identity初始化owner内完成整个有效region的内容初始化，再复制镜像/发布Ready；保持配额、复用和失败回滚，不擦除loader持有的镜像。
- [x] 1.3 定向核对destroy→create复用、较短新镜像、镜像外旧内容、identity fixture初始化和原镜像保真；不得把错误现状断言留作修复PASS。

## 2. 原路径验证与交付（已完成，2026-10-04）

- [x] 2.1 复验原region/PT/guest耗尽回滚与Running拒绝，完成RV64构建；记录原guest因独立boot重叠未能执行，并按实证区分模型、真实内容、PTE/TLB和正式C4边界。
- [x] 2.2 回填证据并运行OpenSpec strict，核未混入loader布局、散帧前缀、restart说明、C4/D130/C5或其他agent改动，清理本项专属编译产物。
