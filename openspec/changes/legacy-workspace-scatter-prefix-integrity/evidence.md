# workspace 散帧与连续前缀实施证据

## 代码与边界

`region_grow(start, extra)` 只返回 allocator 中以 `start` 起始的连续 in-use 记录大小；`GuestContext.region_size` 是 GPA 总窗口，`prefix_size` 是连续恒等映射前缀。`ws_grow` 现在仅在 `extra_n == 0` 时尝试连续扩展；已有散帧时从旧 `region_size` 对应的 GPA 尾部追加 HPA 散帧，保持 `region_size = prefix_size + extra_n × 2MiB`。散帧配额与实际分配失败均发生在任何新映射或 metadata 提交前；已分配的本轮 HPA 在失败时归还。

`ws_shrink` 先算出散帧与连续前缀各需归还多少。如果要缩前缀，先调用可能失败的 `region_shrink`；失败时未拆除任何散帧映射，也未释放散帧 HPA。成功后按原 prefix-relative GPA 清除尾部散帧叶，再清前缀尾叶，最后同步 context 并执行原 `hfence.gvma`。`region_free(start, _size)` 按起点查真实 allocator 记录并忽略传入 size；`destroy` 分别归还散帧记录和前缀记录，不将总窗口大小当作实际连续回收长度。

## 验证

- [`host-regression.py`](host-regression.py) 每次从当前 `workspace.rs` 和 `alloc.rs` 读取源码、嵌入一次性宿主 harness，执行 6 个独立场景：连续 grow/shrink、持续散帧、邻区释放后 grow、shrink/free/reuse、跨散帧和前缀的 shrink 失败原子性、destroy/recreate。逐项检查总大小、前缀、散帧数及每个有效 GPA→HPA；释放尾部 HPA 并再次分配后检查旧 GPA 无映射。**6/6 PASS**。
- 失败原子性场景只在真实 `region_shrink` 函数入口加入受控错误返回，检验调用方在 allocator 拒绝时不提前撤销散帧。其余 allocator/workspace 函数体来自当前生产源码。lifecycle、MMU 叶表、frame accounting、console 与 hfence 是宿主模型；该回归不代表真实页表写入、TLB 或 all-hart 撤销。
- 使用 rustup stable 与独立 `/tmp/scriptos-scatter-prefix-rv` 对 HiveBase library 执行 `--locked --offline --release --target riscv64gc-unknown-none-elf` 构建，**RC 0**。构建后 `cargo clean --target-dir` 删除 228 项、44.9 MiB；`rustfmt --check`、`git diff --check` 和 OpenSpec strict 均通过。

## 实际 guest 页表与回收

[启动布局修复](../legacy-boot-image-hpa-overlap/evidence.md)后，以同一源码构建完整 release guest，并运行原 `run.sh interactive` 的隔离副本。副本只给 QEMU 增加 Unix HMP monitor 参数，用 `xp /1gx` 直接读运行中动态 workspace `W2` 的 G-stage 2 MiB 叶 PTE；原脚本、隔离脚本、QEMU argv、构建产物摘要、控制器、15 次原始 monitor 读回、完整 guest/runner 日志和机器可读断言均收录于[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/legacy-workspace-scatter-prefix-integrity/evidence/20261005-scatter-guest.zip)（SHA-256 `897549d9428f80f0bf44e209bc9944d8da0cf680d85b2ae331d73a243456373f`，109190 字节）。包内 manifest 对每个文件另存摘要，读取后重新校验通过。

W2 启动记录的 G-stage root 为 `0x81220000`，monitor 找到其唯一有效 prefix 叶：GPA `0x8e200000` → HPA `0x8e200000`。先创建相邻 W3，再 grow W2：GPA `0x8e400000` → HPA `0x8e600000`。destroy W3 后再次 grow W2，原叶保持 `0x8e600000`，新 GPA `0x8e600000` → 回收的 HPA `0x8e400000`，quota 为 6 MiB。两次 shrink 分别使尾叶、首散帧叶归零；destroy/recreate W2 复用同一 root 后旧散帧叶仍为零。guest 正常 SRST，`run.sh` RC 0，日志出现 F2 双 guest 收口。相同观测流程独立成功运行两次；归档为最后一次完整记录。隔离运行目录约 64 MiB 的磁盘镜像和编译产物保存在忽略的 `target` 中，证据包没有复制这些大文件。

该证据覆盖单 hart QEMU 中的实际页表写入、GPA→HPA 布局和撤销后的 PTE 读回。W2 probe 运行，但没有对每个散帧 HPA 执行 guest 负载读写；TLB 生效、跨域读写与多 hart 撤销仍属正式 MM gateway/all-hart 门，未在本 change 代签。
