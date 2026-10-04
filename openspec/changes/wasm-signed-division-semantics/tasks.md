## 1. Signed division 机械修正

- [x] 1.1 复核两个位宽的栈表示、division/remainder规则与现有Error出口；未修改源码下的有效模块偏差由[2026-10-03审计](../poc-to-target-cutover/reviews/20261003-wasm-runtime.md)复现。
- [x] 1.2 修正i32.div_s/i64.div_s的除零和不可表示商，返回原Error::Trap，保留正常商的位宽及入栈规则。
- [x] 1.3 增加合法Core模块回归，覆盖MIN/-1、除零、正常正负除法、MIN余数；通过捕获import断言正常结果，Err(Error::Trap)与host panic区分。
- [x] 1.4 执行定向数值corpus与4项既有MVP回归；正常74指令/6次print保持，单独记录metadata测试不代表runtime支持，清理专属缓存。结果见[evidence/results.md](evidence/results.md)。
- [x] 1.5 完成OpenSpec strict、引用与范围检查，回填IPC/Native/WASM证据边界；不据此推进WASM-1、M1或C5 apply。
