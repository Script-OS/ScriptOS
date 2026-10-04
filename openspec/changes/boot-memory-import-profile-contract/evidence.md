# Boot memory import 构建 profile 同步证据

## 选定构建事实

- `crates/shared/src/boot_memory_import.rs` 用 `c4-memory-import` 条件编译选择 SOSMMI5/revision 5、24-word header、16-word root、v5 transfer digest domain，或 SOSMMI6/revision 6、38-word header、19-word root、v6 domain。C4 header 追加14-word memory policy，root追加virtual/preserve/resident三项limits；record header及object/page/bulk payload保持3/52/24/16 words。parser逐构建只接受选定revision，无runtime双decoder。
- `crates/boot/verify-formal-abi.sh` 的正式C4构建为 boot、HiveBase、kernel、SYSTEM services及Native roots传入`c4-memory-import`；各 crate 的feature链进入同一shared常量。`crates/shared/src/system_boot.rs`按这些常量计算最大stream：C3 `24+16×19+128×55+1024×27+128×19=37,448` words /299,584 bytes；C4 `38+16×22+128×55+2048×27+128×19=65,158` words /521,264 bytes。
- `crates/shared/src/boot_private_handoff.rs`的物理arena为C3 4MiB/1024页、C4 8MiB/2048页；`crates/sos-kernel/src/vm.rs`的独立leaf attachment ceiling为C3 1024、C4 4096。serialized maximum不是可同时提交的live页数；admission仍按实际stream字节向上取整transport页，与semantic页共同计入本构建物理与leaf峰值。

## 文档与验证边界

- 本次只更新`memory-service.md`的当前物理容量、schema、seal及stream公式，`startup-and-exit.md`的当前profile/容量说明和架构索引摘要。保留C2/C3带日期checkpoint、单revision解释、transport-only及MM唯一private Candidate/registry；`mm-import-window-retirement-contract`的逐页回收提交点另行处理。
- [原MM handoff审计](../poc-to-target-cutover/reviews/20261003-mm-handoff.md)记录C4 shared codec 8项及`mm_initial_handles_and_wired_import_capacity_are_exact`的已运行host证据，包括选定revision拒绝另一格式。本轮为文档事实同步，不重跑构建、签名或QEMU，也不把host测试称为完整BOOT-1/MM-2运行验收。
- `openspec validate boot-memory-import-profile-contract --strict --no-interactive`、本地链接与限定diff检查通过；本次没有更改Rust、ABI、容量常量、phase或C5 apply。架构正文和索引中并行M1设计hunk未纳入此项提交。
