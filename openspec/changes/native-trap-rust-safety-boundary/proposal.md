# Native trap 的 Rust 访存安全边界

## Why

Native 客户端审计 NC25 确认 P2：`runtime-native::trap::invoke` 是公开安全函数，但能够执行携带数值用户地址的 Receive、TakeResult、AuditDrain 等请求。`TrapCall` 是无 lifetime 的可复制寄存器值；构造器只检查类型、长度和 canonical wire。安全调用方可以从 `&[u8]` 取得地址，或将包含局部数组地址的请求带出作用域，再交给安全的 `invoke`。

正式 kernel 在 copyout 前检查当前 Process、AddressSpace、resident mapping 和写权限，随后执行实际 store。这些检查不能证明 Rust 对象仍存活、没有不可变借用或被别的 Rust 对象占用。合法、可写映射不等于 Rust 允许本次写入。现有 asm 的 SAFETY 注释把 canonical wire 和内核授权作为全部依据，缺少调用方的对象寿命与别名义务。

判定依据是原公开签名、纯值表示与真实 copyout 路径的因果链。[审计报告与证据](../poc-to-target-cutover/reviews/20261003-native-client.md)包含54项原有 host tests及仅编译的构造器观察；本轮未执行 guest trap、无效访存或实际 UB，不声称内核授权绕过。

## What Changes

在既有最低层原始 trap 执行入口明确 Rust unsafe 契约；逐个复核现有 SYSTEM 服务、Native memory/heap 与 probe 的真实调用点，保证执行期间的读写范围、对象寿命、别名和映射效应满足各自 operation。纯值请求构造和返回解码继续由同一 shared wire 检查，不将其当作内存安全证明。

本项已在原执行入口和现有消费者处实施；[实施证据](evidence/20261005-native-trap-safety.md)记录逐类访存义务、编译与回归结果。修复范围限原客户端边界与必要调用点，不新增 executor、capability、service、借用 registry 或兼容入口，不升版 KernelABIRevision，不改变内核的权限、copyout 或提交语义。完整形式门在十一根目标构建后停于已知的 checked machine profile 摘要漂移；该生成物由独立的 `formal-profile-artifact-reconciliation` change 处理。

## Capabilities

`skip_specs: true`。本项修正 Rust 包装层的访存责任表达；[Native ABI v10.0及其继承条款](../../../docs/interfaces/kernel-abi/native-abi-v10.0.md)继续持有寄存器与 operation 契约，不复制或新增 wire 需求。Rust 语言依据见[安全与别名规则](https://doc.rust-lang.org/stable/reference/behavior-considered-undefined.html)及[inline assembly 访存规则](https://doc.rust-lang.org/stable/reference/inline-assembly.html#rules-for-inline-assembly)。

## Impact

预计修改 `crates/runtime-native/src/trap.rs` 的最低层执行签名和文档，以及实际调用它的 `system-services`、`runtime-native` feature modules和 contract probe。原 `FnMut(TrapCall)` host seam 逐个核查，不为方便通过编译包一层无条件安全转发。

不混入普通应用装载、用户认证、VFS、stream或 `/app`/`/deps` 的实现；原 NATIVE-1、C5/C6/C7及真实运行验收继续由既有任务持有。本审计不打开第二个 ActiveBatch或C5生产 apply。
