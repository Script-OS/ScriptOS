## 1.2：不同源码与 Cargo cache 路径下的干净构建

2026-10-13，使用两份独立上游 checkout、两份独立 Cargo cache 与两个全新 target 目录完成离线构建。A/B 两份源码均从固定 commit 克隆，应用同一补丁，复制同一锁文件和默认配置；构建前 target 目录均不存在。Cargo cache A/B 分别从既有 `target/m1-tools/cargo` 缓存复制，没有安装或更新依赖；设置 `CARGO_NET_OFFLINE=true`。

固定输入：

- RustSBI commit：`b317b3092d0d508bd8248f1d06dc8e0d144b4f21`
- 唯一补丁 SHA-256：`51f94952235bb7f6ffd43d2ab5ca3ef10be7d7eedca07682a73d8c817ba9c969`
- 完整 Cargo.lock SHA-256：`cbb9097eed47692bd8bd3669c4c321af9a99ebbf76405cb53a183497822d1f60`
- `config.toml` SHA-256：`9e855b1104722de1eeb784db0ed2cd43330cc7a610b416799964d79b4c1a76e8`
- rustc：`1.97.0-nightly (4b0c9d76a 2026-05-10)`，commit `4b0c9d76ae7d387229caea55cfa73c280b08b8a7`，host `x86_64-unknown-linux-gnu`，LLVM `22.1.4`
- cargo：`1.97.0-nightly (a343accce 2026-05-08)`
- objcopy：实际调用路径 `/home/lordcasser/workspace/projects/ScriptOS/target/m1-tools/rustup/toolchains/nightly-2026-07-20-x86_64-unknown-linux-gnu/lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-objcopy`，`llvm-objcopy, compatible with GNU objcopy`，文件 SHA-256 `f0a16c03da2abd203e9c70ac6565ccc16c6bb70525435c86c0510a328d87c9a0`。`target/m1-tools/bin/llvm-objcopy` 是指向该文件的工具入口。
- target/features/profile/build-std：`riscv64gc-unknown-none-elf` / `jump` / `release` / `core,alloc`

两份实际输入路径不同：

| 构建 | 源码 checkout | 有效 `CARGO_HOME` | 独立 `CARGO_TARGET_DIR` |
| --- | --- | --- | --- |
| A | `target/evidence/m1-20261013/path-independent/a/source` | `.../a/cargo` | `.../a/target` |
| B | `target/evidence/m1-20261013/path-independent/b/source` | `.../b/cargo` | `.../b/target` |

两组共同使用 `RUSTUP_HOME=$PWD/target/m1-tools/rustup` 和以下编译 flags；每组将其中两个实际路径替换为自己的绝对路径：

```text
-C relocation-model=pie
-C link-arg=-pie
--remap-path-prefix=<absolute source checkout>=/rustsbi
--remap-path-prefix=<absolute effective CARGO_HOME>=/cargo
--remap-path-prefix=<nightly-2026-05-11 rustlib/src/rust>=/rust-src
```

每组执行的命令：

```sh
CARGO_NET_OFFLINE=true RUSTC="$RUSTC" RUSTFLAGS="$RUSTFLAGS" \
  CARGO_HOME="$CARGO_HOME" CARGO_TARGET_DIR="$CARGO_TARGET_DIR" \
  "$CARGO" build --release -p rustsbi-prototyper \
    --target riscv64gc-unknown-none-elf --features jump \
    -Zbuild-std=core,alloc --locked
target/m1-tools/bin/llvm-objcopy -O binary \
  "$CARGO_TARGET_DIR/riscv64gc-unknown-none-elf/release/rustsbi-prototyper" firmware.bin
```

结果：两份完整 bin 通过 `cmp` 逐字节相同，均为 245,760 bytes，SHA-256 `e357bf25978dabdbdf5458b5f7a9f240b8f8da55e5c1129bfa33ffe186a5a32b`。对两份 bin 的 `strings` 结果扫描到的 40 个绝对路径字符串完全相同：23 个以 `/cargo/` 开头、17 个以 `/rust-src/` 开头；没有 `/home/`、`/tmp/` 或 checkout 路径。固件中没有可见的 `/rustsbi/` 字符串。

该结果证明本 host/toolchain 下，所记录的源码、Cargo cache 和 rust-src 映射消除了这两组目录差异；它没有命中历史锁定摘要 `e176b0bb6e38bf2d8a044737fb106d52bd9a8b3f84bf138e06eeed7426408d6b`，也不证明历史差异已完全归因、跨 OS 可复现或平台行为验收通过。后续脚本修改、摘要更新、QEMU/boot 平台门仍待 1.3–1.5。

原始命令身份与逐次版本、输入 SHA 保存在 `target/evidence/m1-20261013/path-independent/{a,b}/build.meta`；构建日志为 `{a,b}/build.log`，objcopy 后的完整候选和路径扫描分别为 `{a,b}/firmware.bin` 与 `{a,b}/embedded-paths.txt`。两个自有 `CARGO_TARGET_DIR` 已各自 `cargo clean`；复制的临时 Cargo cache 也已清理。

## 1.3：构建入口与拒绝路径

`crates/boot/build-fw.sh` 将映射改为从实际源码绝对路径、实际有效 `CARGO_HOME` 和固定 rustc 的 `lib/rustlib/src/rust` 计算来源前缀，并分别映射至 `/rustsbi`、`/cargo`、`/rust-src`。构建子进程显式使用计算后的绝对 `CARGO_HOME`；发布阶段检查 `mv` 状态，失败时返回非零且不会打印“固件就绪”。固定的 RustSBI commit、May-11 工具链、target、features、build-std、locked lock、唯一 patch 和产品期望 SHA 均未改变。

验证记录（2026-10-13）：

- `sh -n crates/boot/build-fw.sh` 通过。原脚本在固定上游树运行，设置 `RUSTUP_HOME=target/m1-tools/rustup`、`CARGO_HOME=target/m1-tools/cargo`、`CARGO_NET_OFFLINE=true`；源码绝对路径为 `/home/lordcasser/workspace/projects/ScriptOS/crates/boot/target/fw/rustsbi-upstream`，effective Cargo home 为 `/home/lordcasser/workspace/projects/ScriptOS/target/m1-tools/cargo`，rust-src 前缀来自 `nightly-2026-05-11` 的固定 sysroot。`llvm-objcopy` 得到候选 SHA `e357bf25978dabdbdf5458b5f7a9f240b8f8da55e5c1129bfa33ffe186a5a32b`，与 1.2 A/B 完整 bin 逐字节一致。
- 原脚本仍用 `e176b0bb6e38bf2d8a044737fb106d52bd9a8b3f84bf138e06eeed7426408d6b` 作准入摘要，因此构建以非零退出并报告摘要不匹配；没有发布 `crates/boot/target/fw/rustsbi-prototyper.bin`，EXIT trap 清理临时候选。完整日志为 `target/evidence/m1-20261013/env-fw-pathmap-script.log`，保留候选为 `target/evidence/m1-firmware-platform/script-candidate.bin`。这不是摘要门通过。
- 隔离脚本副本将 lock 追加一个换行后，在获取源码前以 RC 1 拒绝 lock 漂移；另一隔离副本含正确 lock/patch、固定 commit 和额外未跟踪源码文件，以 RC 1 拒绝未知源码状态。输出分别保存在 `target/evidence/m1-firmware-platform/supply-lock-check.log` 和 `supply-source-check.log`。
- 幂等早退分支在隔离 fixture 验证：fixture 内脚本副本和候选文件使用该候选的测试摘要，RC 0 并报告既有固件已校验。这个 fixture 只验证早退控制流；它没有修改产品脚本中的历史摘要，也没有接纳候选。
- 发布测试使用系统真实 `mv` 和原脚本发布代码片段：不存在的目标 parent 返回 RC 1、无成功消息且 EXIT trap 删除临时文件；有效目标返回 RC 0、固件就绪消息存在。日志为 `target/evidence/m1-firmware-platform/publication/{missing,success}.log`。
- 后续边界复核发现已有目标为目录时真实 `mv` 会将临时文件移入目录并返回 RC 0。发布路径现先拒绝目录目标（`-d` 也覆盖指向目录的 symlink），移动后再确认目标为文件且 SHA 仍等于锁定值。测试直接抽取当前脚本发布代码块，以真实 `mv` 覆盖普通目录、目录 symlink 与有效文件：前两者均 RC 1、没有“固件就绪”、临时文件由 trap 清理；有效文件 RC 0 且最终 SHA 匹配。结果 `target/evidence/m1-firmware-platform/publication-boundaries/results.json`。本项为 fixture 控制流验证，没有重跑完整 RustSBI build。
- 候选摘要和日志提取后，已在固定 upstream checkout 执行 `cargo clean`，移除 851 个文件（605.0 MiB）；清理日志为 `target/evidence/m1-firmware-platform/rustsbi-cargo-clean.log`。产品 SHA 未更新；由于历史产物/完整来源环境仍未复现，1.3 的构建只能证明新规范路径下候选产物稳定并被旧门拒绝。

## 1.4：候选固件平台覆盖

候选 firmware SHA-256 为 `e357bf25978dabdbdf5458b5f7a9f240b8f8da55e5c1129bfa33ffe186a5a32b`。主线程使用候选运行 SYSTEM9 candidate-first formal QEMU，严格 observer PASS、RC 0。

`verify-mp.sh` 的 frozen RAM 期望值依据正式 `f571914` 六条 legacy reservation 更新为 110/146（512M）及 110/402（1024M），并添加说明：服务镜像范围 `0x8f600000..0x8fe00000` 比首版五条布局多保留4个2 MiB extent；没有放宽帧预算。更新后的脚本 SHA-256 `b94921d0431a53e6e7306f573f95b29d82c103976f60acbadb316712ca8db6f3`。用它、候选 firmware 与 boot ELF SHA `a2d5a7b7f136c23cb61773006f8fc27b8202d16e53bb56055388161a11f6da66` 在隔离目录跑完整矩阵，QEMU 10.1.5，RC 0：

- `-smp 1/2/4` 的 enabled/online mask、secondary start、RPC/halt acknowledgement、remote translation/icache acknowledgement 精确通过。
- 512M：256 frames、110 reserved、146 free；1024M：512 frames、110 reserved、402 free。两者 `0x90000000` 高位 frame alloc/free roundtrip 通过。
- 日志：`target/evidence/m1-firmware-platform/mp-final/run.log` 与 `mp-final/crates/boot/target/{mp1,mp2,mp4,ram512,ram1024}.log`；输入 SHA 在 `mp-final/input-sha256.txt`。

独立固件 probe 收据 `target/evidence/m1-20261013/firmware-probe/receipt.json` 与原始 `qemu.log`（QEMU 10.1.5，exit 0，无 timeout）记录：HS startup、legacy getchar 非阻塞返回 -1、HS illegal instruction 到 HS stvec、VS illegal instruction 经 hedeleg.bit2 到 VS stvec、`stimecmp` 可读写且 SBI TIME 后收到 cause 5 的 STIP，以及 SRST 请求后 QEMU exit 0 且未到 failure continuation。探针源码、linker、ELF SHA 分别为 `0af71fe90b98d33b89c4fe3364d3d05b489ae8fee8b869ab73aa6ed6a3e229d6`、`1ea87acd6b4be816977937802d420588ab903a2ffede6cb7f18bdb547a76a1d3`、`e5fa0e1ae078417ed377c62e386d9249ede62d76e5964a4714d5370cf533c62e`。SRST 请求之后没有执行 FailContinuation；timer trap stvec cause 为 5。delegation probe 仅覆盖 illegal-instruction / hedeleg.bit2；misalignment/hedeleg bit0/4 未额外测。它是独立裸机 probe，不代表生产 timer scheduler 或普通 ScriptOS target 已覆盖。上述未测边界明确保留。

## 1.5：锁定摘要更新与原构建门

所有 1.4 范围内的验收通过后，将 `crates/boot/build-fw.sh` 的产品期望 SHA 更新为候选 `e357bf25978dabdbdf5458b5f7a9f240b8f8da55e5c1129bfa33ffe186a5a32b`。随后使用固定 May-11 toolchain、固定 commit、唯一 patch、仓库锁、offline Cargo cache，通过原 `sh crates/boot/build-fw.sh` 完整重建；脚本打印“固件就绪”，RC 0。发布文件 SHA 与期望值一致，Cargo.lock SHA 仍为 `cbb9097eed47692bd8bd3669c4c321af9a99ebbf76405cb53a183497822d1f60`，源码 HEAD 仍为 `b317b3092d0d508bd8248f1d06dc8e0d144b4f21`，工作树只含唯一批准 patch。完整 build log `target/evidence/m1-firmware-platform/final-build-fw.log`。该步骤实际经过 hash gate，而非仅修改期望值后提前退出。

固件上游 checkout 自有 Cargo target 已在保存候选和日志后 `cargo clean`。路径映射、工具入口说明已同步到 `openspec/dev/build-and-toolchain.md`；脚本语法、`git diff --check`、五份相关 Markdown 的 fence/local-link 检查通过。子任务首次调用全局 OpenSpec 时因 PATH 缺 Node 未运行；主线程随后使用已有 bundled Node 和项目内固定 OpenSpec 1.11.0 执行 `openspec validate firmware-build-path-reproducibility --strict`，RC 0，日志 `target/evidence/m1-20261013/firmware-openspec-strict.log`。没有安装 devbox 或一般系统依赖。1.5 仅关闭本固件构建前置，ordinary 和完整 M1 继续开放。
