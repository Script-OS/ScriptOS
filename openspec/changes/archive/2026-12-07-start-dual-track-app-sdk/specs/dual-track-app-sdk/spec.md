## Purpose

让 Rust 应用用同一个入口和控制台接口构建为原生 PIE 与 WebAssembly，并由 ScriptOS 的常规执行路径运行。

## ADDED Requirements

### Requirement: 同源的最小 Rust 应用

应用 MUST 可以在一个 Rust 源文件中定义入口并输出字节，无需手写汇编或根据 ELF 和 WASM 选择业务实现。相同程序的两个构建产物 SHALL 能从 Shell 的 VFS 路径启动，输出相同字节并在主函数返回后结束。

#### Scenario: 一个示例从两条执行轨运行
- **WHEN** 用户构建同一示例为 RISC-V PIE ELF 和 MVP WASM，并依次执行两个文件
- **THEN** 两次都显示示例的输出，Shell 在各自运行结束后能够继续执行命令
