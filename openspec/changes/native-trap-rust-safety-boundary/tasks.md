## 1. 原客户端边界修复

- [x] 1.1 按实际operation列出raw invoke的读、写、mapping/custody效应与Rust寿命/别名义务，复核当前真实消费者。
- [x] 1.2 在原最低层invoke声明unsafe契约，保留pure TrapCall编码、返回decoder及既有wire，不增加安全转发旁路。
- [x] 1.3 逐个调整真实直接调用和FnMut注入点，以原存储/owner证明支撑最小unsafe边界；不以批量unsafe包裹替代复核。
- [x] 1.4 回归原host tests，验证安全直接调用的编译拒绝、合法调用点的目标构建，并运行受影响正式ABI/consumer门；profile 摘要漂移单独跟进。
- [x] 1.5 回填实际证据与缓存清理记录；区分host、目标构建与guest执行，不代签NATIVE-1或C5用户闭环。
