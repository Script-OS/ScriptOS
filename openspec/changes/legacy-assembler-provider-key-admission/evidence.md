# 旧装配器 provider 键准入实施证据

## 旧 owner 与拒绝边界

旧 IPC-REG 以键为单槽，同名 register 只覆盖共同 `ASM_PID`，而每个 `Entry` 各自记录 `reg=true`；`provider_name_of` 从表中返回首个条目。旧 `reconcile` 在包读取和键检查之前便移除旧条目、撤旧注册。现在新图的 name/revision 先复制到固定数组；变更/新增包在任何旧效应撤销前读完 package 与内容 revision，并把 descriptor 保存在本轮固定数组。同 revision 条目直接使用现存 descriptor。重复 entry name、单包重复 p 键、跨 entry 同键或包读取失败均以 `reconcile REJECT` 返回，保留旧活跃条目与注册。通过准入后复用已验证 descriptor，注册和 L-Raise 继续原路径；同一 entry 的 revision 替换可重新提供原键。

## 验证

- [`tests/run.py`](tests/run.py) 复用已有的[旧装配器宿主 adapter](../legacy-assembler-transitive-withdrawal/tests/run.sh)，由当前 assembler/registry 源码提取原函数与表，使用临时 store/IPC-REG 数据面。**17 项通过**：原10项移除、替换与 L-Raise 控制，新增7项覆盖冷图跨 entry 重名、增量图撞已存 provider、单包重复键、重复 entry name、不可读包、内容 revision 不可达和上限4条唯一键图。拒绝用例断言旧表/注册无变化，不把审计时接受歧义图的错误观察算作修复通过。原控制中的同 entry 同键 revision 替换、失败 revision 不自动重试及唯一键冷/增量收敛保持通过。
- 从 `crates/sos-services` 用已安装的 rustup stable toolchain、独立 `/tmp/scriptos-provider-target` 执行 `cargo build --locked --offline --release --bin service-assembler`：**RC 0**，链接配置为该 crate 原有 RV64 平铺镜像设置。现有 shared 未使用项告警与本项无关。`cargo clean --target-dir /tmp/scriptos-provider-target` 清掉157项、24.7MiB专属产物。
- `rustfmt --edition 2021 --check`、`git diff --check`、本项与 umbrella 的 OpenSpec strict 及本地 Markdown 引用：通过。

宿主 adapter 用模型替代实际 store checkout、IPC 和 guest 调度；RV64 构建不执行服务。当前原 NORMAL 启动仍因缺 boot ELF 在 preflight 返回1，另有独立[kernel ELF/HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md)，故未运行真实 guest F1 装配，不据此代签普通 `/app`、`/deps` 或正式 D71 typed bindings。
