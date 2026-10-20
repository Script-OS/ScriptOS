# BP2 初始对象的同盘预置接点（2026-10-20）

`InitialBlueprintSeed` 接收原始 Assembly、configuration、Selection 字节。它只用于离线生成新镜像；启动时是否采用该 Selection，仍由 assembler 对原 Package/Assembly 闭包完成验证并提交同一个 journal。

## 两遍的边界

第一遍按原 Package provisioner 写盘并挂载，读取真正提交的 Package Ref sequence。测试用这些行构造 `NativeAssemblyRecord`。第二遍按同一原 Package 顺序写盘，同时在 assembler 的 domain 放入 Native source 和三个初始对象，并用 assembler 原有的 retention key 为三个对象建立 Ref。第二遍重新挂载，逐行核对 Assembly 中的 revision、winner record 和 sequence，且每行属于该 source 的 forest；它不接受调用者推测的序号。

配置中的完整 loader target 必须等于该 Assembly record 与原 source Action；Selection 的 StoreId、WorkspaceId 和 next configuration ObjectId 必须匹配。初始记录不接受 `last_usable`。M1 镜像 writer 还把已签 StartupData 的 Selection locator 与所预置字节的原 RawStore ObjectId 比较；有一边缺失也拒绝。

## 验证

- `cargo test -p packaging --lib raw_image::tests::fixture_raw_layout_round_trips_and_refuses_overwrite --locked --offline`：通过。测试从第一遍实际 Ref 行构造三对象，第二遍确认 Package 行不变，挂载后读取三个 retention Ref；错 record ID 和重新构造了完整配置/选择链的伪造 sequence 均被拒绝。
- `cargo test -p scriptos-system-services --lib assembler_raw::assembly::tests --locked --offline`：13 项通过，覆盖同一 retention key 下的原 assembler writer/recovery。
- `cargo check -p packaging --bin build-m1-machine --locked --offline`：通过；`git diff --check`：通过。

生产 `build-m1-machine` 仍传 `None`。当前机器独立选择的是 `native-content` 测试 Action；已打包的普通 service-loader 尚未进入受批准 source、catalog、配置和默认图。控制调用、Ready/停止、Guest 启动也未闭合，因此 BP2/BP3/M1 均保持开放。
