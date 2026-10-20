# 普通 loader ELF 与离线包：构建边界

基底为 `3b950692`。这一片把 BP3 已有的配置读取函数接到一个实际 Native 入口，并打通了从 RV64 ELF 到签名 Package 的离线校验；机器仍未选择它启动。

## 路径

1. `scriptos-service-loader` 核对 EntryContract `[0x78;16]`、`NoEnvironment`、无 provisioning，再从 terminal StartupData argument 解析 `LoaderStartBinding`。它用本进程的 `ProcessSelf` 和 `Namespace` 对 `/system/loader/configuration` 做有界 range read，核对长度、EOF、payload digest，最后解析 canonical `ServiceBlueprint`。缓冲区按图格式的 `MAX_BYTES` 分配，不按 256 KiB 的配置对象上限分配。读取或解析失败走 Native fault。
2. `build-native-loader-package` 的 `notes OUTPUT_DIR` 模式生成当前 Native profile 的 ABI/imports notes：Entry role、同一个 Contract ID、空 content/service imports。链接时由 `service-loader-linker.ld` 把 notes、加载页、RELRO 和 RISC-V attributes 放到校验器要求的位置。
3. 包模式接收 **已构建 ELF**、外部 PKCS#8 key 和九份实际 build fact record；从 ELF note 和 EntryContract 形成 manifest，签署 detached provenance，并用现有 `native_profile::check_package` 与 `verify_package_provenance` 复核。它不代替编译器观察，也不从 ELF 猜 source/compiler/Cargo/linker 事实。

## 本地核对

- 自定义 RV64 target 的 release build 通过；`llvm-readelf -l -A` 观察到 ET_DYN、零基址入口、三个不重叠 `PT_LOAD`、唯一 `PT_NOTE`、`PT_GNU_RELRO`、`PT_DYNAMIC`、`PT_GNU_STACK` 和一个 `PT_RISCV_ATTRIBUTES`。新链接布局的 image end 为 `0x15000`（21 页），后续机器预算必须按实际工件核算。
- 用临时 Ed25519 PKCS#8 key 和本次构建的九份观察记录运行包模式，通过完整 package/profile/provenance 检查，输出约 68 KiB ELF、manifest、entry contract 和 attestation。该 key 未进入机器 trust roster；临时 build facts 只用于本地闭环，不是 M1 签名部署证据。
- `cargo test --offline -q -p scriptos-system-services service_loader --lib`：9 passed。旧 `native-content/consumer.elf` 作为反例被拒绝，因为其 EntryContract ID 为 `[0x77;16]`；删掉 `compiler.record` 后包模式也拒绝签署。`openspec validate c5-service-startup-blueprint --strict` 通过。

## 仍开放

Guest 入口在解析图后主动 fault：它还没有机器认证的 workspace/budget 输入，也没有 assembler/PM 的 scoped launch、status、stop 协议。当前 M1 producer 仍选 `native-content` fixture，初始 Selection locator 仍为空，机器 catalog/trust/budget 未批准这份包。因此这片只证明构建和校验入口，不把 BP2、BP3 或 M1 标记完成。下一步应沿原 assembler owner 接通真实授权和控制协议，再更新机器 source、初始 config/Selection 和独立批准事实。
