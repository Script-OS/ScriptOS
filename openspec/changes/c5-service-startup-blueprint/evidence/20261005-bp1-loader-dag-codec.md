# BP1 loader接口与默认DAG codec（2026-10-05）

## 交付与边界

新增[格式无关入口合同](../../../../docs/interfaces/service-protocols/workspace-loader-v1.0.md)与[默认DAG v1字节格式](../../../../docs/interfaces/storage-formats/service-blueprint-dag-v1.0.md)。`shared::service_blueprint` 的无分配借用parser和caller-buffer encoder固定32-byte header、136-byte node、12-byte edge，以及64节点/2016边上限。节点绑定非零exact PackageRevision digest、Entry ordinal、必需目标和现有 `ResourceLimits`；边保留不同的 `Requires`/`StartAfter` kind。parser拒绝错版本/保留位/长度/排序/重复与缺失引用/环，encoder回读同一个parser。

`check_admission` 在任何launch之前比较调用方给出的本地workspace和受信预算，按既有 `ResourceLimits::fits_within` 逐节点核声明 ceiling，然后调用只读节点检查回调。子 ceiling 可重叠，不静态相加冒充资源预留；整图已知最低实际需求、真实reservation与父级当前占用仍由assembler/MM/PM原owner在副作用前核对。该回调必须由assembler/Package原owner核exact revision、实际provider与scoped grant；测试中模拟拒绝只能证明接口会传播拒绝，不能代替真实machine approval、排他资源预留或普通launch。没有新增kernel opcode、handle tag、daemon或第二个配置owner。

## 验证

- `CARGO_TARGET_DIR=/tmp/scriptos-bp1-target cargo test -p shared --test service_blueprint --offline --quiet`：退出0，4/4；包括固定header/精确roundtrip、两种边保留、错版本/长度/容量/保留/节点/引用/环、错workspace/revision/provider/grant、单节点超预算/页数越界、子 ceiling 可重叠和失败前不调用节点检查。
- `CARGO_TARGET_DIR=/tmp/scriptos-bp1-target cargo test -p shared --offline --quiet`：退出0；lib 223/223，新codec集成4/4，其余shared测试目标均通过。
- `CARGO_TARGET_DIR=/tmp/scriptos-bp1-target cargo test -p shared --features boot-handoff --lib --offline --quiet`：退出0，265/265。
- `rustfmt --edition 2021 --check crates/shared/src/service_blueprint.rs crates/shared/tests/service_blueprint.rs`：退出0。旧模块的 dead-code 警告仍存在；新文件没有格式差异。
- 专属 `/tmp/scriptos-bp1-target` 清理前约371 MiB，测试后删除；主树 `target` 未触碰。

本切片没有运行所选loader、assembler普通launch、同盘配置、真实ResourceLimits或guest Ready/Stop。BP2–BP5及B1/F1/A2等原生产依赖仍开放；本收据不作为M1登录、shell或`/app`、`/deps`验收。

Root 对固定 `f2a1a40b` 的[独立逐项审计](../../poc-to-target-cutover/reviews/20261005-bp1-loader-codec-review.md)接受结构解析与静态 ceiling 比较的 host 证据；持久 Action 目标合同另行核对。91 个真实 shared 输入与提交逐 blob/bytes/mode/SHA 相等；Root 直接 rustc 的原集成目标 4/4、独立 oracle 3/3 通过，含四节点全部 4096 个图、最大图和全部严格截断。它不代签本收据中的 Cargo 全套结果，也不完成真实资源预留或 guest consumer。
