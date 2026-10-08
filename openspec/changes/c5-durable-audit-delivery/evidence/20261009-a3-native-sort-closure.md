# A3 2.3e：Native sort 资源证明的模块闭包

此片只修原证明的源码指纹闭包，不修改 Package 业务或排序算法。2.3c、压力预留与完整 M1 另验。

## 原因与修复

此前 `f2b10e5a` 将完整 composition checker 拆为共享模块，`lib.rs` 从6个变为19个声明。原 sort guard 仍钉旧 lib 指纹。新 producer-v11 的 Gate1 已从实际 ELF 生成图，随后因该指纹以 RC1 停止，未追加 sort bounds或完成最终depth门；这份失败保留。

源码与图核对：Package `native_profile::check_package` → `native_elf::check_package_contents` → `NativeLoadRecipe::parse`，以及 attributes/dynamic 路径，仍只有原 Relocation、ImportSymbol、ExportSymbol、version tuple 四类排序。新 composition 的四个 sort callsite没有进入该 Package 路径；它们未获得新递归界。guard现钉 lib 与19个模块，补13新增module指纹，原 `sort_bound` 函数、4096/16384数量界、Rust ipnsort/pivot指纹及递归公式字节保持。未来模块变化/未知类型仍拒绝，不能只改单lib hash继承旧界。

## 实际验证

- Gate2使用已提交 producer-v10 的原 Package ELF，与未提交2.3c业务分离。原 VU ELF/call-depth functions、AWK、sort verifier和131072预算执行RC0：`OK _start 127472`；全部直接输入及运行期间源稳定。
- stdlib guard回归实际生成原八个递归排序界；复制源码到独占外部小目录后，改变一个新增module字节被原fingerprint门拒绝，未知sort元素类型被原allowlist拒绝。未改仓库产品；297047字节临时副本已清理，所有真实源哈希前后相同。
- 原失败Gate1、旧guard、当前guard/全部模块、旧Package ELF/其原Cargo与profile输入、实际脚本/日志/收据，以及只读inventory v1/v2保留于同目录manifest/连续part。v1清单将新生成图误称old graph；v2明确实际producer-v11/f2b来源，v1作为草案历史保留。

本片没有运行新guest或Cargo；旧Package实际Cargo provenance沿原producer-v10。未复制私有key或外部compiler/tool/rlib blobs；工具身份留在原收据。此处不签新2.3c Package门、Assembler或完整formal ABI、A3压力/两侧资源、M1。
