## 1. signed-LEB 负常量解码

- [x] 1.1 核对 signed LEB128 规则、`rd_i32`/`rd_i64` 的所有调用者及旧 change 指出的边界。
- [x] 1.2 最小修正符号扩展位点，不修改既有 division change、Error 分类或 parser 总体支持面。
- [x] 1.3 增加合法 MVP 模块回归，经 `parse`/`run` 捕获负 i32/i64 常量并覆盖关键编码边界。
- [x] 1.4 复现修复前错误现状；运行定向 WASM runtime tests，记录结果和专用 Cargo target 清理。
- [x] 1.5 执行本项 OpenSpec strict、链接与 diff 检查，记录证据边界；不宣称 validator 或 production WASM 支持完成。
