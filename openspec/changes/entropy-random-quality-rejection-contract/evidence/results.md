# Random quality 拒绝分类验证（2026-10-04）

`RandomInterface v1.1 §5` 将已定义但不匹配生产 profile 的 quality 归为 `NotAuthorized`，shape/range/保留值错误归为 `InvalidRequest`。共享 `RandomQuality` 定义 1=`Cryptographic`、2=`DeterministicTest`；`RandomEndpointRequest::decode` 接受 2，拒绝 0、3 和高位保留值。生产 `serve_random_fill` 的 quality 门在 identity、clock、Buffer Describe、清窗和 `core.generate` 之前，本次只把该门的 status 从 `InvalidRequest` 改成 `NotAuthorized`。同一请求的 caller/profile 入口与其他分支未改。

`python3 openspec/changes/entropy-random-quality-rejection-contract/evidence/proof.py`：RC0，一次执行。脚本从当前 `entropy.rs` 提取完整的 typed request `match` 和 quality 拒绝分支，在临时 host Cargo 工件里链接真实 `shared` decoder，并执行：

| quality wire 值 | decoder | provider status | 隔离效果 |
|---:|---|---|---|
| 2 | 合法 `DeterministicTest` | `NotAuthorized` | counter/output/Buffer Describe 未变 |
| 0、3、257 | `InvalidShape` | `InvalidRequest` | counter/output/Buffer Describe 未变 |

隔离 seam 的提交函数只记录 status；counter/output 是哨兵，Buffer Describe 计数为零。脚本同时核对真实生产源码中 quality 门在上述 effect 前，实际执行的是该门和真实 decoder，而非仅 `include_str` 断言。它没有执行 guest trap、真实 Buffer custody 或完整 DRBG；这些仍需 C5 正式 runtime 证据。

`CARGO_TARGET_DIR=/tmp/scriptos-entropy-quality-target CARGO_INCREMENTAL=0 RUSTC="$(rustup which rustc --toolchain stable)" rustup run stable cargo test --locked --offline -p scriptos-system-services --bin scriptos-entropy`：RC0，7/7 host tests 通过，1 条既有 `package_recovery.rs` dead-code 告警。正式构建按 `crates/boot/verify-formal-abi.sh` 的 Entropy contract，以 `nightly-2026-07-20`、`targets/scriptos-rv64.json`、`build-std=core,compiler_builtins`、`c4-memory-import` 和 entropy linker执行：RC0，一次；ELF 116656 字节，SHA-256 `412f9496c04b6964b2841d9b2e6a101a2672adbc4f8316a9f051f8d71f514e7e`。编译中的 `mm_registry_anonymous`、`mm_core` 和 `package_recovery` 告警属于未改代码。

`python3 openspec/changes/entropy-random-quality-rejection-contract/evidence/stack_gate.py` 从仓库 formal verifier 提取原 `verify_native_call_depth` 函数，对本次 ELF 执行同一 128 KiB root stack/递归边界：RC0，`OK _start 12272`。这是一根 Entropy ELF 的局部门，不是完整 formal ABI gate。该一次性 helper 已随过程件清理，可从[当次脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/entropy-random-quality-rejection-contract/evidence/stack_gate.py)恢复。`openspec validate entropy-random-quality-rejection-contract --strict`、`git diff --check` 均 RC0。专属 Cargo target 峰值 279 MiB，记录 ELF 摘要后删除。
