# 旧 G-stage 根窗口中间表分离实施证据

## 原 owner 与改动

`pt_alloc` 仍从固定2MiB slab first-fit 分配32KiB完整组，返回16KiB root 和 `root+0x4000` RAM 中间表；`pt_free` 仍按 root 回收整组，编译期断言64组。原组的12KiB余量中，首4KiB现作为 MMIO 中间表，剩余8KiB填充。`build_identity_map` / `build_offset_map` 清 root 及连续两张中间表，再写RAM root[2]；`build_mmio_map` 只在第二张表写 root[0]。kernel、shared cache、clone 和 ramdisk 仍共用 root[2] 下的RAM表及原PTE权限。旧 A/B fixture 分别沿 `lifecycle::create_kernel_fixture` / `create_workspace_b_fixture` 调用；动态 guest 与B2探针不增加MMIO映射。workspace 的 grow、散帧map/unmap、shrink均仍由 `root+PT_GROUP_MID_OFF` 派生RAM表。

## 验证

- [`tests/observe.rs`](tests/observe.rs) 直接导入当前完整 `mmu.rs`，使用16KiB对齐root及同一连续8KiB区域内两张4KiB中间表。`rustc --edition=2021 --test .../observe.rs` 后运行：**3 passed, 0 failed**。A/B的kernel、cache/clone、ramdisk、MMIO预期HPA和权限保持；root[0]/root[2]指向不同表；低`0x05000000`与高`0x90000000`额外别名均消失。RAM叶unmap、重新map到B HPA不影响相邻RAM或MMIO；同组重新初始化清掉两张表中的旧内容。
- 复跑既有 [`legacy-guest-create-backing-initialization/tests/run.sh`](../legacy-guest-create-backing-initialization/tests/run.sh)：**3项memory + 4项原allocator宿主测试通过**。其中64组耗尽、完整组释放后再次取得64组通过；该fixture将原`alloc.rs`复制到临时目录并仅为宿主region backing追加测试用重定位，未改变页表组算法。
- `RUSTC="$(rustup which rustc --toolchain stable)" CARGO_INCREMENTAL=0 cargo build --locked --offline -p hivebase --lib --release --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-gstage-target --quiet`：**RC0**。现存未使用代码等警告不涉及本项；`cargo clean --target-dir /tmp/scriptos-gstage-target` 删除专用产物228项、44.8MiB。
- `rustfmt --edition 2021 --check` 检查本项3个Rust源码和host observer、`git diff --check`、本项本地Markdown链接以及 `openspec validate legacy-gstage-root-table-separation --strict --no-interactive`：通过。

宿主walker只读取PTE，不执行CSR/TLB、guest或设备访问。保留路径的完整QEMU启动仍受独立 [kernel ELF/HPA重叠](../legacy-boot-image-hpa-overlap/proposal.md) 阻塞；本项不将宿主结果当成硬件G-stage或正式C4/Device、M1用户闭环验收。此前审计的原始观察保留于[报告](../poc-to-target-cutover/reviews/20261004-legacy-gstage-topology.md)，修复只针对旧owner。
