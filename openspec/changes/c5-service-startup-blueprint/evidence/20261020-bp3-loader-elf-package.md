# 普通 loader ELF 与离线包：构建边界

基底为 `3b950692`。这一片把 BP3 已有的配置读取函数接到一个实际 Native 入口，并打通了从 RV64 ELF 到签名 Package 的离线校验；机器仍未选择它启动。

## 路径

1. `scriptos-service-loader` 核对 EntryContract `[0x78;16]`、`NoEnvironment`、无 provisioning，再从 terminal StartupData argument 解析 `LoaderStartBinding`。它用本进程的 `ProcessSelf` 和 `Namespace` 对 `/system/loader/configuration` 做有界 range read，核对长度、EOF、payload digest，最后解析 canonical `ServiceBlueprint`。缓冲区按图格式的 `MAX_BYTES` 分配，不按 256 KiB 的配置对象上限分配。读取或解析失败走 Native fault。
2. `build-native-loader-package` 的 `notes OUTPUT_DIR` 模式生成当前 Native profile 的 ABI/imports notes：Entry role、同一个 Contract ID、空 content/service imports。链接时由 `service-loader-linker.ld` 把 notes、加载页、RELRO 和 RISC-V attributes 放到校验器要求的位置。
3. 包模式接收 **已构建 ELF**、外部 PKCS#8 key 和九份实际 build fact record；从 ELF note 和 EntryContract 形成 manifest，签署 detached provenance，并用现有 `native_profile::check_package` 与 `verify_package_provenance` 复核。它不代替编译器观察，也不从 ELF 猜 source/compiler/Cargo/linker 事实。
4. 后续接入 `build-m1-machine.py` 的原单次冻结输入构建：host packager 先生成 notes，`service-loader.rs` 通过 `global_asm!(include_str!(...))` 在本次 Rust 编译内嵌入 descriptor；原脚本保留实际 ELF、Cargo dep-info、九份 build fact 和签名包。这一候选包不进入当前 machine catalog/source/Selection。

## 本地核对

- 自定义 RV64 target 的 release build 通过；`llvm-readelf -l -A` 观察到 ET_DYN、零基址入口、三个不重叠 `PT_LOAD`、唯一 `PT_NOTE`、`PT_GNU_RELRO`、`PT_DYNAMIC`、`PT_GNU_STACK` 和一个 `PT_RISCV_ATTRIBUTES`。新链接布局的 image end 为 `0x15000`（21 页），后续机器预算必须按实际工件核算。
- 用临时 Ed25519 PKCS#8 key 和九份观察记录运行包模式，通过完整 package/profile/provenance 检查。该 key 未进入机器 trust roster；此试运行只核包模式。后续正式 producer 使用机器 roster 内的外部测试 key，保留的 ELF 与包内 `program/main.elf` 逐字相同，62,480 字节，SHA-256 `d559461bda401c263214148a8a60b807901f17d7d678f704722a442c9a3794aa`。
- `cargo test --offline -q -p scriptos-system-services service_loader --lib`：9 passed。旧 `native-content/consumer.elf` 作为反例被拒绝，因为其 EntryContract ID 为 `[0x77;16]`；删掉 `compiler.record` 后包模式也拒绝签署。`openspec validate c5-service-startup-blueprint --strict` 通过。
- 用 `nightly-2026-07-20`、机器 roster 内的外部测试签名 key 运行正式 `build-m1-machine.py`：24 次调用全部通过，包含原 9 个 SYSTEM/4 个 normal 根、新增的四阶段 loader 构建和包校验、两侧 kernel、source 组装及 HiveBase。`completed.json` 的 SHA-256 为 `0f8ad5d85bcae6957c3bd8eb6230ff3dcde0d4248605cc6774090b424647a4b5`，`source_inputs_unchanged=true`、`runtime_admission=false`；13 个 Native root 的 Stack/SP proof PASS，收据 SHA-256 `90571618af49f793420a113feed5c30813b88579ed34e104b2c34f1c9eec1e7b`。实际 Cargo dep-info 包含生成的 `notes.S`。
- 首次可信 key 的 `prepare-kernels` 曾拒绝 SYSTEM assembler root 8：其 ELF 有四条 Rust 闭包 vtable 的 `R_RISCV_RELATIVE`，而原 root policy 要求零重定位。把 `with_raw_bound` 在两个调用点展开并保持同一 deadline/cleanup 顺序后，SYSTEM/normal assembler 的实际 ELF 均为 `There are no relocations in this file`；`scriptos-system-services` 库测试 373 passed。第一次完整镜像组装后，Stack/SP proof 因 Oct20 后的源码 pin 过期停止。复审新增的固定 codec、有限范围读取、迭代 DAG 和二分查找，没有新增被审计 sort 类型或递归边；更新 pin 后，原门单独通过，再以同一冻结输入完整重跑取得上述正式 PASS。
- 使用该完整产物运行原 `verify-formal-m1-system-qemu.py --native-namespace-mainline --ordinary-completion-consume`，Guest PASS、输入稳定、没有超时；九个 SYSTEM Ready、Namespace mainline 和 completion consume/finish 均由原 observer 看到，共 217 个事件。Guest 收据 SHA-256 `7fe3c8cfe81b6bdb050371584276380e4fa45cd71f04588066c159938b6d54ce`。此运行仍消费机器当前独立批准的 fixture，不是候选 loader 的 Guest 验收。

## 仍开放

Guest 入口在解析图后主动 fault：它还没有机器认证的 workspace/budget 输入，也没有 assembler/PM 的 scoped launch、status、stop 协议。当前 M1 producer 虽保留了 loader 候选包，机器仍选 `native-content` fixture，初始 Selection locator 仍为空，机器 catalog/trust/budget 未批准这份包。因此这片只证明构建和校验入口，不把 BP2、BP3 或 M1 标记完成。下一步应沿原 assembler owner 接通真实授权和控制协议，再更新机器 source、初始 config/Selection 和独立批准事实。
