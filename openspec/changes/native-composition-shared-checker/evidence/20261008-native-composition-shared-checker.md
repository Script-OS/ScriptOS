# Native composition checker 共享实现

父提交 `743a00eeef50dcea961dc48b1eef5e49614cd16a`。本 change 完成 F1 guest consumer 的纯检查代码复用前置。完整 F1/F2、Package 内容读取与闭包保留、Assembly、machine scoped grant、普通 MM Prepared、NORMAL 和 M1 保持开放。本片没有执行 guest。

## 改动

原 packaging 的 13 个 composition 模块迁入现有 `package-native-core`：dependency、state、external view、namespace/projection、initial capability、service/capability/deployment、selection/import/correspondence 和 load plan。9 个公开模块和 4 个 private helper 保持原可见性；packaging 直接重导同一公开模块与类型。没有新增 crate、runtime owner、Cargo dependency/feature、wire、操作号、签名输入或 fixture。

迁移只适配显式 `alloc` 类型/宏/集合、两个 canonical Raw ObjectId 调用和借用 doctest 的 crate 路径。原 seed 的纯 payload hash 原样归入原 `shared::raw_store` owner，seed 和 composition 共用同一函数、原摘要域与 exact bytes。它不建立 claim、business Ref、发布来源或读取权限。

Root 逐文件还原上述适配后，全部 13 个文件与迁移前 bytes 相同。原 bounds、参数、错误、检查次序、canonical 编码和借用生命周期未变。完整 SOSNSEL2 的独立 evidence 重建与 SOSWSEL2 对完整独立 composition 的核对仍是原入口；workspace finals 没有自证入口。

## 最终验证

独占 target `/tmp/scriptos-native-composition-core-target-20261008-v1`；证据 envelope `/tmp/scriptos-native-composition-core-evidence-20261008-v1`。固定 `nightly-2026-07-20`，jobs 2、incremental 0、受控环境；六个最终 `-v3` 门均使用 `--offline --locked`。真实 argv、环境、stdout/stderr、RC、628 项 repository 输入的前后 SHA 清单均保全，最终源码在六门前后相同。

| 门 | 实际结果 |
| --- | --- |
| `cargo test -p package-native-core` | 11 unit + 1 compile-fail doctest passed，0 failed / 0 ignored |
| `cargo test -p packaging` 完整范围 | 419 passed / 0 failed / 25 ignored；其中 lib 193 passed / 21 ignored，原 signed fixture、golden、canonical selection/import 与 placement integration 门继续运行 |
| shared 无默认 feature | `cargo check` RC 0 |
| shared 仅 package-format | `cargo check` RC 0 |
| core RV64 `riscv64gc-unknown-none-elf` | `cargo check` RC 0 |
| core 实际 `targets/scriptos-rv64.json` | `cargo build --lib --release -Z build-std=core,alloc,compiler_builtins` RC 0；实际生成 rlib，无 guest 执行 |
| 原 placement borrow 正反编译 | 最终实际 host core rlib：修改仍被 placement 借用的 bases，RC 1 且唯一错误 E0502；相同 API 去掉修改，RC 0 |
| 本片 17 个 Rust 文件 | `rustfmt --check --config skip_children=true` RC 0 |

六个原 packaging unit tests 随模块移入 core，packaging lib 从 199 降至 193，core 从 5 增至 11；不是丢失测试。原 ignored 结果保留，不当作已运行通过。首次 core 编译因 test module 缺少显式 `alloc::Vec` 报 E0425/RC 101；仅补该 test import。v2 六门均通过后，移除 production 的 unused `vec` import，将宏放入原 test module，最终 v3 六门再次通过。初始失败日志、v2 日志与输入清单保留。原其他模块的既有 warning 未在本片扩大修复。

## 证据与边界

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/native-composition-shared-checker/evidence/20261008-native-composition-shared-checker.tar.xz)保存迁移前后源文件、最小闭包调查、机械差异核对、真实测试/编译收据、borrow 正反例与所用实际 core rlib、最终 ScriptOS rlib/dep-info，以及外部只读 review。长度、SHA 和逐成员回读见[归档回执](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/native-composition-shared-checker/evidence/20261008-native-composition-shared-checker-archive.json)。仅保留本片选定编译产物，不宣称保全整个 Cargo cache、registry、工具链或完整可重执行的 compiler dependency closure。

在归档完整回读和独立 commit/push 后，清理本片独占 Cargo target。其他 agent 的目录、共享 target、firmware 和原有工作区修改保留。

静态编译与 host signed-fixture 检查不会建立 guest 的已认证 Package 内容、完整 closure retention、allocator/stack/deadline 准入、Assembly、LaunchAuthority、Prepared 或 Start。实际 source→checked plan consumer 仍须沿原 Package、assembler 和 MM/lifecycle owner 继续实现与验证。
