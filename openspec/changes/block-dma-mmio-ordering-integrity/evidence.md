# VU block DMA/MMIO ordering 实施与验收（2026-10-05）

## 边界与修改

核对 `block_main` 的 pinned coherent DMA 取得、`clear_dma`/队列激活，`prepare_request` 的 header/status/descriptor 写入，`mark_dispatched` 后的 entry→`avail.idx`→QueueNotify，`wait_for_completion` 的中断关闭、`used.idx`→used element/status/data，以及 timeout 的 reset/reactivate。`virtio-mmio-core`/`virtio-block-core` 只编排寄存器和请求形状，不拥有 CPU mapping、DMA 背板或生命周期。HiveBase 的独立 boot adapter 在每次寄存器访问前后用 `fence iorw,iorw`；其 boot queue 用独立 release/acquire。VU 只修改自己既有 `MmioRegisters`，未移入纯机制 core，也未修改 HiveBase。

保留原 `fence(Ordering::Release)` 对 descriptor/available entry→`avail.idx` 的 R/W 发布，以及 `used.idx` 后的 `fence(Ordering::Acquire)`。VU `write32` 现于 volatile MMIO store 前执行 `fence iorw,o`，使此前 coherent RAM store（包括 `avail.idx` 与清零队列）和 MMIO 访问先于设备寄存器输出。`read32` 于 volatile load 前执行 `fence io,i`，给连续的配置寄存器读取与 reset/ACK 写→读建立 I/O 顺序；load 后执行 `fence i,rw`，使寄存器观测先于后续 RAM 使用。修正了旧注释中“volatile 自带 MMIO ordering”的错误断言。没有新增状态、权限、ABI、deadline 或重试，也未改变 Staged/Dispatched、Write/Flush 效果未知的 reset 规则。

## 实际目标产物与汇编

- 源文件 SHA-256：`4049ee958bc1d5c816c90c64ef807fc9eab5a5c8e9137e82af674ae4f92cd981`。目标：`targets/scriptos-rv64.json`，`os=scriptos`，RV64 little endian。`rustc 1.99.0-nightly (9f36de775 2026-07-19)` / LLVM 22.1.8，Cargo 1.99.0-nightly；反汇编为 Homebrew LLVM `llvm-objdump 23.1.1`。
- 与正式 C4 driver 相同的构建命令（独立 `CARGO_TARGET_DIR=/tmp/scriptos-block-ordering-target`，隔离检出 `/tmp/scriptos-block-ordering-wt`，RC 0）：

  ```sh
  RUSTC="$(rustup which rustc --toolchain nightly-2026-07-20)" \
  RUSTFLAGS='-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none -C link-arg=-Tcrates/runtime-native/driver-linker.ld' \
  cargo +nightly-2026-07-20 build -Z json-target-spec -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem --locked --offline \
    -p scriptos-system-services --release --target targets/scriptos-rv64.json \
    --features c4-memory-import --bin scriptos-block
  ```

- 实际 `scriptos-block` ELF SHA-256：`38e42baa867db12eb60f8dd7df78bfe4eb19a0ee0d9e980fb449af97a50e0beb`。原始反汇编摘录及精确命令见 [rv64-disassembly.txt](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/block-dma-mmio-ordering-integrity/evidence/rv64-disassembly.txt)。`0x23a8` entry store → `0x23ac fence rw,w` → `0x23b4 avail.idx` store → `0x23b8 fence iorw,o` → `0x23c0 QueueNotify` store。completion 的 InterruptStatus load/ACK store/再次 load 分别由 `fence io,i`、`fence i,rw`、`fence iorw,o` 包围；`0x2580 used.idx` load 后 `0x2598 fence r,rw`，再读 used element/status。reset helper `0x3022` 起先调用带 I/O fence 的 status store，再轮询带 I/O fence 的 status load、QueueReady load；`clear_dma` 的 release 位于 reactivation 前。实际编译器内联与非内联调用点均按 adapter 展开，不以 source-string 或简化 fixture 代替目标证据。

## Host 与真实 guest

- 独立 target 执行 `cargo +stable test --locked --offline -p virtio-mmio-core -p virtio-block-core -p scriptos-system-services --lib --bin scriptos-block --release --quiet`：四组分别 **204、1、8、3 passed**，合计 216，0 failed。它们覆盖 codec、queue、adapter、transport core 与 reset/unknown effect，均为 host mock/纯机制证据，不证明 MMIO 硬件排序。
- 隔离检出从本源生成 C4 机器 profile，SHA-256 `320e4d03e433f266b69f5011fd202891c88dd5a9c56750ed6a5087f610f59909`；按 `verify-formal-abi.sh` 原生参数构建 boot/kernel/十一根。boot SHA-256 `2cc275f639cc6515e662155aaf0f6db8e777ced03e158e72958d23ebdb3ab6c5`；kernel SHA-256 `bb0ec42d75c313135fe08866e38f57230723049bdb6a5451aed9373707740fa5`。正式脚本的 host、cross、ELF 和 call-depth 阶段通过，但 `check-architecture-debt.sh` 因 `pid_message_ipc=847>819`、`raw_hpa_gpa=626>610` 返回 1。把隔离检出的 block 文件恢复为未改动 HEAD 重跑，两项仍为 **847/819、626/610**；本项不改这些债务，也不把正式门记为通过。
- 之后仅取正式脚本的原签名 raw builder 与 `formal_signed_raw_image_passes_kernel_root_semantics` 段，对同一 profile/ELF 构建 100,663,296-byte raw，语义测试 **1 passed / 0 failed**。输入 raw SHA-256 `6ff8b7b86bd3c1903a66fe0d933caa9228974349ac40b73acde0bc74f18e48ff`。这不是绕过债务门后宣称正式 gate 通过；它只提供真实 guest 的独立一致输入。
- QEMU 11.1.1 实际设备运行命令（以 raw 私有副本执行；观察 150 秒后仅终止自有 QEMU，`rc=0` 是 SIGTERM 后进程状态，**不是自然 guest 通过**）：

  ```sh
  qemu-system-riscv64 -M virt -cpu rv64 -m 512M -smp 1 -nographic \
    -bios /tmp/scriptos-block-ordering-wt/crates/boot/target/fw/rustsbi-prototyper.bin \
    -kernel /tmp/scriptos-block-ordering-target/riscv64gc-unknown-none-elf/release/boot-formal-c3 \
    -global virtio-mmio.force-legacy=false \
    -drive if=none,file=/tmp/scriptos-block-ordering-run.raw,format=raw,id=ordering \
    -device virtio-blk-device,drive=ordering,bus=virtio-mmio-bus.0 \
    -device virtio-rng-device,bus=virtio-mmio-bus.1 \
    -trace events=/tmp/scriptos-block-ordering-trace.events,file=/tmp/scriptos-block-ordering-trace.log
  ```

  Trace 开启 `virtio_blk_req_complete`、`virtio_blk_rw_complete`、`virtio_blk_handle_write/read`、`virtio_queue_notify`、`virtio_mmio_write_offset`、`virtio_mmio_queue_write`。完整 31,115 行 trace SHA-256 `6e124d019a346604ce1f72935d881638605b83b3eacd75dbbc56ed17c7050798`，原始关键行见 [guest-device-trace.txt](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/block-dma-mmio-ordering-integrity/evidence/guest-device-trace.txt)。最后一次 block Status=0 reset 后，再设置 QueueReady=1、Status=0xf；该段设备处理 **451 Read、16 Write、473 status=0 completion、475 ACK**，没有非零 completion status。六个 `QueueNotify`→`req_complete status=0` 区间内无 Read/Write handler 事件；因本 VU 只提交 Read/Write/Flush，**推断**它们是 Flush，而 trace 本身没有打印 request type。私有 raw 副本 SHA 从输入值变为 `f408e89fed99022a6b30240225e9e7c6839de8437f8de4ce03cf9f27822703ce`，证明实际设备写入发生。console 到 HiveBase 交接 anchor，未有十一根 Ready/正常关机证据。

QEMU 的顺序执行不能替代弱序 RV64 硬件验证；本项的硬件顺序依据是实际 ELF 中正确的 `fence` predecessor/successor 集合。B workspace block2144 的迟到完成、错误 offset 与旧 transport 生命周期另属既有审计，不由此项完成。未修改原 cutover task、DEV-1、C5 登录/shell/普通 `/app` 或 `/deps` 状态。

`rustfmt --edition 2021 --check`、限定 `git diff --check`、本项 Markdown 本地链接与 `openspec validate block-dma-mmio-ordering-integrity --strict --no-interactive` 均通过。已移除本项专属约 2.0 GiB Cargo target、225 MiB 隔离检出与两份 100,663,296-byte raw、全量临时 trace/log；只保留上面两份精简原始证据。清理后磁盘可用约 43 GiB。
