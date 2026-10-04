## 1. 合同与当前证据同步

- [x] 1.1 对照 §256/§258/§310、shared descriptor/provider policy 和 producer/Entry，记录 Package grant/Ready5、assembler grant/Ready6、Buffer operation ceiling1的独立依据；接口与磁盘 wire revision1保持不变。
- [x] 1.2 仅更新 catalog 接口合同/当前 phase、包存储架构开头与 §2.12.2、bootstrap catalog 当前交付/验收段和 PKG-1 Status 一行；保留 dated checkpoint、未来用户 Promote/GC 和 receipt 不授执行权的边界。
- [x] 1.3 区分原 C4 guest 出口、本轮 host corpus和静态源码接线，不宣称新增 ELF/QEMU 或普通用户 `/app`/`/deps` 验收；不改变 task/phase/apply/VERIFIED。
- [x] 1.4 核引用、数值与限定 diff，运行 OpenSpec strict 和文本检查；只在文档同步完成后勾选本项，不修改实现或签名链。
