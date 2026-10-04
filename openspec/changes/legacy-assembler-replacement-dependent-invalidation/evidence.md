# 旧装配器替换时依赖者失效实施证据

## 原 owner 与改动

原 `reconcile` 替换条目时只清该条目旧注册和绑定；依赖它的 B/C 即使所用 provider 键消失，仍 active、保有 used binding 和自己的注册。现在复用 `remove_entry` 的有界反向可达计算，在任何替换旧效应撤销前，由原 `Entry.bind` 固定所有 revision 替换根及其传递依赖者。先停用受影响消费者并清所有绑定，再注销受影响条目的旧 provider 键；最后按新图顺序以已通过包预检的 descriptor 重装。未受影响的同 revision 条目不重新 checkout/注册，失败且没有旧活绑定的同 revision 条目仍跳过。`MAX_ENTRIES=4` 原表足以使闭包有限终止，不新增持久图、owner 或 registry 协议。

## 验证

- [`tests/run.py`](tests/run.py) 复用[原装配器 current-source 宿主 adapter](../legacy-assembler-transitive-withdrawal/tests/run.sh)，以当前 `reconcile`、`dependent_closure`、`remove_entry`、注册函数和表定义编译。**15 项通过**：原10项移除/替换/L-Raise/不自动重试控制，以及5项换键三层链（新图消费者位于 provider 前仍无残留 active 键/绑定）、替换失败三层链、相同键成功、共享依赖全解绑、有限旧绑定环及无关条目保留。环测试比较同图冷装配的最终 provider 键，并核新 descriptor 无旧绑定。受影响条目可能是 inactive 或 cold-failed，测试只把实际活跃键和绑定有效性作为收敛事实。
- [`legacy-assembler-provider-key-admission/tests/run.py`](../legacy-assembler-provider-key-admission/tests/run.py) 追加7项准入回归共17项通过；原[传递移除测试](../legacy-assembler-transitive-withdrawal/tests/run.sh)10项通过。其摘录器增列共享 `dependent_closure`，仍从当前生产源码提取函数；没有把旧错误观察断言充作修复通过。
- 从 `crates/sos-services` 用 rustup stable、独立 `/tmp/scriptos-replacement-target` 执行 RV64 `cargo build --locked --offline --release --bin service-assembler`：**RC 0**；现存 shared 未使用项告警与本项无关。随后 `cargo clean --target-dir /tmp/scriptos-replacement-target` 删除157项、24.7MiB。
- `rustfmt --edition 2021 --check`、`git diff --check`、本项/umbrella OpenSpec strict 和本地 Markdown 引用：通过。

宿主 adapter 的 store、IPC-REG 和进程生命周期是模型；RV64 构建不执行 guest。真实 F1/VERIFY QEMU 仍受缺 boot ELF 及独立[kernel ELF/HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md)阻断，因此未代签普通 `/app`、`/deps`、正式多版本绑定或整机收敛。
