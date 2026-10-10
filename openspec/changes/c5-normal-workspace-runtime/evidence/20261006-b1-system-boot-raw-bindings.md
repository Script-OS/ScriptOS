# B1 SYSTEM boot RawStore 三项投影

## 原合同与边界

本片属于原 B1 2.2/2.3 的批准后数据对账前置。`M1BootTopologyPolicyProfile::system_boot_raw_bindings()` 返回原 `RawStoreBootDomainBinding` 的三行数组：由同一 checked topology 的 SYSTEM semantic roster 定位 Audit、Package、Assembler，读取对应 root profile 的实际 `u64` RootRoleId，再从同一 `M1RawStorePolicyProfile` 读取 SystemAudit、SystemPackage、SystemAssembler 的 domain 与 operation mask。完整行按实际 role 排序，满足原 boot authorizer 的 canonical table 合同。

没有把 enum ordinal、C4 role 常量或域号当实际身份，也没有复制 domain registry。构造器已经检查 SYSTEM 九根、normal 四根与九 caller policy 的完整性；方法只读这些已检查值。它依赖含 final kernel approval 的 topology，不能回用作 pre-ELF 编译输入，不生成 capability grant、业务域状态或 runtime table，不证明实际 RawStore provider 消费了它。

Identity、Credential 和 normal 的四名 caller 没有 SYSTEM BootRoot 授权行。现有 `RawStoreObjectPutStreamTable::new` 还从 C3/C4 boot bindings 建业务 stream 域槽；真实 M1 接线必须让同一原九域 policy 提供完整业务状态及实测 staging 预算，三行仅投影 SYSTEM boot 授权。后续须共同闭合同一 provisioning 的 pre-ELF 机器值、真实 raw ELF/初始 grants/Ready、final topology 逐字段对账，以及 ordinary/normal 真实身份授权和 transport consumer。不能仅更换常量表或把三行当成九 caller 消费闭包。

## 固定输入与验证

源码基线为 reviewer docs commit `7255b3c79d04d7072844abd24df3de767c439b66`，最终唯一 Rust WIP 为 `crates/shared/src/boot_policy.rs`，91650 bytes，SHA-256 `85f9f2c061dbfcce870e055399ccf0d3473af9ac3806b395c6573e53bba59ccf`。原 topology 测试增加投影和原 authorizer 用例，没有增加 production feature、更改 v3 digest preimage 或放宽原 gate。

| 最终命令 | 结果 |
|---|---|
| stable 1.98.1，`cargo test --locked --offline -p shared --lib` | RC=0；230 passed、0 failed、0 ignored |
| 同 toolchain，`cargo test --locked --offline -p shared --lib --features boot-handoff` | RC=0；273 passed、0 failed、0 ignored |
| scoped rustfmt、B1/umbrella OpenSpec strict、`git diff --check` | RC=0 |

两配置是重复执行部分同一用例，不合计为唯一测试数。初版两套测试亦 RC=0，其源码和日志另保全为 preliminary；之后收紧 identity 负例，以上结果全部来自最终源码。完整 argv、controlled env、toolchain/hash 与原日志在归档；matching RUSTC/RUSTDOC、incremental=0、jobs=2、host RUST_MIN_STACK=67108864。Luna 只读最终核对通过。

具体覆盖：

- 原 policy 的投影为 role `[3,8,11]`、domain `[5,1,4]`；任意 SYSTEM role `[41,19,83,7,66,3,28,55,12]` 配合独立 domain/mask 后，实际排序为 role `[12,55,83]`、domain `[211,731,509]`、mask `[5,3,9]`，整行来源关系保留。
- 三行各测试全部十个 operation，原 gate 的允许 domain 或拒绝与每个 mask bit 逐项全等。缺失 role、provider 自身、代际/issuer 漂移、delegation、sender 漂移及无 reply 被拒绝。
- Normal 使用合法 envelope、同 role=11、subject/issuer generation=5、operation=1，只把 workspace 从 SYSTEM 的1改为2，原 gate 拒绝；此负例独立验证 workspace 隔离。
- ordinary User 在 workspace=1、ordinary System 在 workspace=1/role=package instance=8/generation=5，均先断言 envelope well-formed 后被拒绝，避免用非法形状或 workspace 漂移代替 subject/issuer 拒绝。

## 保全与磁盘

归档保全 90 个 compiler depfile/fixture/Cargo 仓库输入（2887304 bytes）、11 份 depfile、最终及 preliminary 源码、完整测试日志、命令/toolchain、三份进度文档和 Git diff。39 个 external compiler/registry 输入只保留 hash；没有 missing 或未保全的 generated depfile 输入，test binaries 只留 size/hash，不保留 Cargo target。归档的大小、SHA、全成员 size/hash 读回结果由本文件下方固定收据给出。

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-system-boot-raw-bindings.tar.xz) 为802688 bytes，SHA-256 `48f79612d164d3d0f1f5da16b205e66a4b43bdead949cccf2881f7df39095622`；127 个文件成员，含126 个 indexed payloads（5012391 bytes）及一份成员索引。全部成员大小/hash 读回全等。归档不包含本外层收据，避免自引用；产品输入与三份进度文档快照逐字节核对当前 checkout。

独立 Luna archive QA 为0项发现，另核全部90个仓库输入、三份进度快照、最终 source hash、两阶段命令/日志和清理数字。提交前 HEAD/index CAS 与全部仓库输入再次保持全等。

本轮独占 Cargo target 已删除：130 files、46015353 logical bytes、52252672 allocated bytes，删除 receipt 已保全。reviewer/其他项目 target 未触碰。清理时宿主磁盘剩余约13 GiB，下一编译继续使用独占、有界 target。

## 仍开放

B1 2.2/2.3/2.5 保持未勾选。未验证真实 M1 raw ELF、Ready、staging/resource、普通授权、本机跨 VM transport、完整九/四根启动、parent lease/local handoff 或 guest；本片不交付 F1/F2/BP3 普通运行链。
