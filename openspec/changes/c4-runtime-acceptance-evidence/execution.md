# C4 审计修复执行记录

> 历史记录：保留初始审计与各日期执行输入。2026-10-03 修复后的当前结论、最终链与出口见 [post-repair-acceptance.md](post-repair-acceptance.md)。

用户授权的 C4 审计修复与联合验收现已完成。唯一 ActiveBatch 已投影 C5 设计门；durable Audit/self-accounting 待裁决，C5 apply 尚未开。

## 2026-10-02 容量修复后的签名链

两次沿官方脚本 root/profile 构建段生成的 `profile-capacity-candidate.rs` 与 `profile-capacity-repeat.rs` 经 `cmp` 完全一致，再安装 checked machine profile。没有放宽 profile 精确匹配或调用图门。

执行命令：

```sh
env SCRIPTOS_C3_BOOT_SIGNING_KEY=/Users/lordcasser/.local/share/scriptos/test-keys/c4-boot-20261002.der \
  SCRIPTOS_C3_RAW_IMAGE_OUTPUT=/Users/lordcasser/workspace/projects/ScriptOS/target/c4-audit-20261002/formal-c4-capacity.raw \
  sh crates/boot/verify-formal-abi.sh
```

RC=0。完整输出保存为 `target/c4-audit-20261002/formal-abi-attempt4.log`。该轮包括 host、cross、实际 ELF、完整调用图、debt、签名 raw 构建和原 kernel root semantics 回读。Package `_start` 115856/131072 bytes；kernel bootstrap 63184/65536 bytes；runtime 最大路径 `formal_progress_generation_exit_rust` 425216/507904 bytes。测试及构建警告仍原样保留。

签名盘 SHA-256 `891c10ad65d39ca0fe8fafb287e2027008a8d66b840f219db9d2c7db75edc99c`，100663296 bytes；kernel `2d39ee520bd8e6bef6bf89d33687c86aa5f5fa922050e10b9bec8883eeb3614f`；boot `76b18fecb43457f0c923f5a808534295a9af18cb507fbc4478f847640c07beaf`；profile `c620fc87905694e505c2be577ddfc7bbc0285c19bceaf49ebc784f303a7b1dd0`。

独立观察器类型工件来自 `build-formal-c4-observer-types.py`：官方 kernel Cargo/codegen 参数仅增加离线 DWARF 或正常编译器 type-size 诊断。debug ELF 不启动、不提供生产地址。`observer-types-capacity/manifest.json` 保存 exact flags、源内容指纹、工具和工件哈希；正常诊断 ELF 的全部 11 个 SHF_ALLOC sections 与交付 kernel 相等，ELF header 相等，完整 ELF 不同（非加载符号元数据），见 `canonical-comparison.json`。GDB 还逐字段比较三层 aggregate 布局。

新盘 `qemu-capacity-new` RC=0：十一种唯一角色的原 caller frame 都提交空 Success reply、sepc 恰推进 4；PM-first；CryptoReady fault-key deposit 已提交且未读取秘密；下一次实际 restore 的 ledger 为 Active/healthy、started/ready mask 均为 2047。输入/命令/PID/RC、原始 GDB/QEMU 日志和冻结脚本在该目录。该运行不代替根死亡或 D90/D130 故障矩阵。同盘重启 `qemu-capacity-restart` 也为 RC=0。原 mount 对重启后的 raw-ready 与 assembler-ready 两份实际盘分别检查：anchor/session/unclean 为 23/3/2，较新盘完成准备后的 22/2/1 恰各增加 1；最后事务为 RecoverOpen。preparation Head ID、Ref sequence 22、396 字节内容及 Object/Ref roots 均不变；Identity 原 recovery 仍为 verified empty。详见两阶段 `observation.json` 与 `comparison.json`。

## 测试启动密钥

用户明确授权自行创建测试密钥。Ed25519 PKCS#8 DER 位于仓库外，文件权限 0600，目录权限 0700；私钥字节未输出、未纳入 Git。`machines/qemu-virt-m1-c3.rs` 的既有测试 trust anchor 已替换为其公钥，未保留旧 anchor 兼容分支。

公开 key ID：`8682143aa614fd8c5bb3ef9a3e066bb4401970205c70a330ef805ca1827d6286`。公开 key bytes：`e6e0fd46bfd4d4f49a7eeda1a00c1b5610b6245a43cfe53c1e5f64425a76de0d`。后续官方构建通过上面环境变量提供文件路径；离线 Native build-provenance 的公开测试 seed 与此启动密钥仍相互独立。

## 失败轮与证据边界

attempt1 的 profile 生成与并行源改动冲突，attempt2 在新增测试的 rustfmt 门失败，attempt3 在容量分类修复前通过；日志分别保留。旧 QEMU 成功轮也仅属于修复前的链。重启 attempt1 的 GDB source 引号错误、attempt2 的缺失 debug 输入均保留失败目录与 driver 输出；不得拼成一次成功运行。

`observer-types-run-3` 曾被错误清理：恢复的是与 run4 相同 SHA 的 debug ELF，旧 manifest 和 build logs 未恢复。该轮不作为类型工件可复现性证明。完整的新类型工件及其原始构建日志保存在 run4 和 capacity 目录。

`test-formal-c4-verdict.py -v` 当前 15/15、RC=0，覆盖拒绝、重复、错代、最后根未提交、提交后死亡、旧 snapshot、非 canonical digest 等负例。Raw physical-capacity core 对照与 Native caller 静态映射单列在容量修复 change；Fake provider 耗尽及 history 数量预算不冒充实际满盘提交。

## 真实持久容量对照与归档

`raw_object_put_reports_real_allocator_capacity_exhaustion_without_commit` 使用原 16 MiB formatter、完整 ObjectPut/claim/COW writer、两次 Flush 和每轮原 mount。45 次合法 256 KiB unique-prefix payload 成功后，原 allocator 返回 `InvalidAllocationCursor`；此时 anchor generation=48，cursor=16601088，committed capacity=16777216。失败前后的整个 image 和 anchor 相等，既有 publication Ref 的 ID/sequence 不变，同 intent 再 admission 仍为 Fresh。没有成功 receipt、没有截断。测试的 Vec 持久图不代替 QEMU Block IPC。

定向 run-01 为编译错误，run-02 为测试错误假设 Ref sequence=1；均保留。修正测试后 run-03 RC=0。随后 release `package_publication_durable` 两项、system-services `package_raw::tests::durable_tests` 两项均通过。日志在 `target/c4-audit-20261002/capacity-corpus/`。

[`evidence/20261002-complete.tar.gz`](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c4-runtime-acceptance-evidence/evidence/20261002-complete.tar.gz) 保存 116 个原始日志/manifest/观察/冻结脚本成员及输入身份，配套 [`SHA 清单`](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c4-runtime-acceptance-evidence/evidence/20261002-complete.sha256) 逐文件核验；归档自身 SHA-256 为 `d911f4068be4a380445951681884aa2e61c41719598b8a4f239a7e2d9261e7e7`。大体积 raw/ELF 保留在 target 原目录，以哈希绑定，不混入日志归档。较早的不完整归档保留为历史输入。

## Clean-checkout formal gate

正式 ABI 门在 clean checkout commit `2272ac64aafe516130b92f95519e1f93bc540831` 重跑，RC=0；`result.json` 的 `tracked_status_after` 为空。提交文件清单未包含 agent/user config 目录。使用工具：`rustc 1.98.1 (48a229cea 2026-09-01)` / LLVM 22.1.8、`cargo 1.98.1 (797e8a9bc 2026-08-05)`、Python 3.14.7。命令通过 `CARGO_TARGET_DIR=target/c4-exit-cargo`、既有测试 signing-key 路径与 `SCRIPTOS_C3_RAW_IMAGE_OUTPUT=target/c4-audit-20261002/clean-checkout-gate/clean.raw` 调用 `crates/boot/verify-formal-abi.sh`；完整参数和绝对路径见 `clean-checkout-gate/result.json`。

Clean-checkout 与 canonical kernel、boot、profile、signed raw 的 SHA-256 全部相同：kernel `2d39ee520bd8e6bef6bf89d33687c86aa5f5fa922050e10b9bec8883eeb3614f`，boot `76b18fecb43457f0c923f5a808534295a9af18cb507fbc4478f847640c07beaf`，profile `c620fc87905694e505c2be577ddfc7bbc0285c19bceaf49ebc784f303a7b1dd0`，raw `891c10ad65d39ca0fe8fafb287e2027008a8d66b840f219db9d2c7db75edc99c`。signed raw 为 100663296 bytes。失败尝试记录保留不变。


## 2026-10-03 pre-repair 证据归档

[`evidence/20261003-pre-repair.tar.gz`](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c4-runtime-acceptance-evidence/evidence/20261003-pre-repair.tar.gz) 独立追加归档 Oct 2/3 的 C4 fault、consumer、clean-gate 与 durable-store 证据；包含 453 个成员（452 个有 SHA-256/长度条目的证据成员及清单），归档 SHA-256 为 `7796abb1121b0a7b318f231577fc0adfe07285845bfa7a741874789cbe051b4c`。从实际解包副本逐项核验清单哈希通过。归档排除 `.raw`、ELF/build/Cargo 缓存、密钥和仍在变化的 `unhealthy-idle-*` 目录；不补造缺失输出。保留 assembler 旧 RC 124、diagnostic 02/03 RC 1、PM 首轮 fixture gate RC 101 及修复后的 build/QEMU RC 0、bad-signature/persistent-corruption 原始日志与 RC、两次真实 consumer run 和离线 store observation（含相对路径失败日志）。

该归档只封存证据，不代表 assembler 修复已通过新 gate；任务 2.2 仍未完成，C4 exit 仍未达成。
