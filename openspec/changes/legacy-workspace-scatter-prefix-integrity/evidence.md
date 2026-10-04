# workspace 散帧与连续前缀实施证据

## 代码与边界

`region_grow(start, extra)` 只返回 allocator 中以 `start` 起始的连续 in-use 记录大小；`GuestContext.region_size` 是 GPA 总窗口，`prefix_size` 是连续恒等映射前缀。`ws_grow` 现在仅在 `extra_n == 0` 时尝试连续扩展；已有散帧时从旧 `region_size` 对应的 GPA 尾部追加 HPA 散帧，保持 `region_size = prefix_size + extra_n × 2MiB`。散帧配额与实际分配失败均发生在任何新映射或 metadata 提交前；已分配的本轮 HPA 在失败时归还。

`ws_shrink` 先算出散帧与连续前缀各需归还多少。如果要缩前缀，先调用可能失败的 `region_shrink`；失败时未拆除任何散帧映射，也未释放散帧 HPA。成功后按原 prefix-relative GPA 清除尾部散帧叶，再清前缀尾叶，最后同步 context 并执行原 `hfence.gvma`。`region_free(start, _size)` 按起点查真实 allocator 记录并忽略传入 size；`destroy` 分别归还散帧记录和前缀记录，不将总窗口大小当作实际连续回收长度。

## 验证

- [`host-regression.py`](host-regression.py) 每次从当前 `workspace.rs` 和 `alloc.rs` 读取源码、嵌入一次性宿主 harness，执行 6 个独立场景：连续 grow/shrink、持续散帧、邻区释放后 grow、shrink/free/reuse、跨散帧和前缀的 shrink 失败原子性、destroy/recreate。逐项检查总大小、前缀、散帧数及每个有效 GPA→HPA；释放尾部 HPA 并再次分配后检查旧 GPA 无映射。**6/6 PASS**。
- 失败原子性场景只在真实 `region_shrink` 函数入口加入受控错误返回，检验调用方在 allocator 拒绝时不提前撤销散帧。其余 allocator/workspace 函数体来自当前生产源码。lifecycle、MMU 叶表、frame accounting、console 与 hfence 是宿主模型；该回归不代表真实页表写入、TLB 或 all-hart 撤销。
- 使用 rustup stable 与独立 `/tmp/scriptos-scatter-prefix-rv` 对 HiveBase library 执行 `--locked --offline --release --target riscv64gc-unknown-none-elf` 构建，**RC 0**。构建后 `cargo clean --target-dir` 删除 228 项、44.9 MiB；`rustfmt --check`、`git diff --check` 和 OpenSpec strict 均通过。

实际 retained guest 的映射、回收与跨域读写尚未验证：主线 `crates/boot/run.sh` 缺 boot ELF，无法构造 QEMU 启动；独立构建记录的 kernel `PT_LOAD`/BSS `[0x8509e000, 0x855e5030)` 又与固定 `service-mm`、`service-ipc-reg` HPA 重叠。此项任务 1.4 保持未完成，需先完成[启动布局修复](../legacy-boot-image-hpa-overlap/evidence.md)并获得真实 guest 证据；本轮不代签正式 MM gateway 或多 hart 门。
