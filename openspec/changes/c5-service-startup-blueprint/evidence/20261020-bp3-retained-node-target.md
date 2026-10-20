# BP3 已提交图的节点目标保留（局部证据）

Selection 的原 RawStore writer 在核验配置和整图目标后、改写 scratch 前复制 DAG payload；提交 terminal 或核验 NoChange 后，把同一字节交给 `RuntimeAssemblyOwner`。owner 复核长度、摘要、SYSTEM 预算和本代 checked Action，并与所选 loader 的配置绑定一起保留。scoped 查询只接受 Kernel `DescribeBinding` 返回的 selector/revision/instance 与图内节点 ID；交接前及错绑定均拒绝。图字段本身不授予 launch 权，后续仍须原 LA/MM/PM 路径。

Host 验证：

- `cargo test -p scriptos-system-services --lib initial_selection --features 'package-verification c4-memory-import m1-boot'`：1 项通过，断言返回 payload 等于已核验配置。
- `cargo test -p scriptos-system-services --lib assembly_runtime::target_owner::tests --features 'package-verification c4-memory-import m1-boot'`：15 项通过，包含交接前、错实例、错节点、错摘要和错长度拒绝。
- `git diff --check`：通过。

本切片没有 scoped request wire、普通节点启动、Ready/stop 或 Guest 验收。生产编译仍需项目自定义 `targets/scriptos-rv64.json` 与构建配置；普通 `riscv64gc-unknown-none-elf` target 不具备 `target_os=scriptos`，不能代替该检查。
