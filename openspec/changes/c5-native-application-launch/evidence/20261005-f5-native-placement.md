# F5 host Native placement 批次核对

范围为 [tasks 3.1](../tasks.md) 的 host 成本和失败边界。产品基线 `33428fe40c8115096c89c70212367491dc2b23b3`，实际执行源码、fixture、命令、输出与 SHA 见[receipt](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261005-f5-native-placement-receipt.json)和[日志归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261005-f5-native-placement-logs.tar.gz)。未运行 ordinary MM Prepared、guest/QEMU、真实应用或运行资源/截止时间故障验收，3.1/F5 保持开放。

## 产品改动与边界

既有 `NativeLoadPlan` 已从同一 checked deployment/immutable graph 固定 closure、recipe、provider 和 relocation。原逐 member API 允许换 bases，所以必须每次重验完整表；[独立审计](../../poc-to-target-cutover/reviews/20261005-native-closure-geometry-review.md)固定了其立方比较次数。本片在原 owner 中硬切 API：

- `plan.place(&bases)` 在任何输出前核数量、所有成员的 end overflow/LOAD alignment 和完整区间两两不重叠。
- 成功值的私有字段只借用同一 plan 和不可变 bases，没有另存一套 geometry、全局 cache 或 runtime authority；Rust 借用阻止视图使用期间修改 bases。
- 视图的 `materialize(member, output)` 不再扫描整个 closure。原 recipe 的 direct provider、binding、relocation overflow 和 output 容量检查仍在写入前执行，recipe 实现未改。
- 改变布局需要结束旧借用再重新 place。成员失败只保留该输出；视图仍可物化原成员和其它成员。不同 member 即使 bytes 相同也不得 overlap，同 member 的多边引用仍复用同一 base。

完整闭包的扫描从每批 `N²(N−1)/2` 对变成 `N(N−1)/2` 对；recipe 仍有 direct provider 局部比较与原 Vec 分配，不把它们误计为零或承诺整个 loader 的相同复杂度。静态 `SOSNLDP1` projection/内容摘要、结构上限、quota 和授权合同未变。没有旧 per-member API fallback。

## 验证

| 命令范围 | 结果 |
| --- | --- |
| packaging lib，独占 target、locked/offline | 148 passed，10 ignored，exit 0 |
| packaging doc | 1 compile-fail doctest passed，exit 0 |
| 完整 packaging，`RUST_MIN_STACK=33554432` | 32 test targets，367 passed、12 ignored、0 failed，exit 0 |
| scaled actual closure，debug | 1 passed、7 filtered，exit 0 |
| 同一 scale test，release | 1 passed、7 filtered，exit 0 |
| rustfmt check、git diff check、OpenSpec strict | 通过 |

既有 corpus 的整批循环先 place 一次，再逐成员对照 relocation oracle、recipe 输出、最终权限和尾部 sentinel。负向保留 bases 少/多、首成员 misalignment/overflow、不同相同字节成员 overlap，并覆盖未请求的末成员地址无效。成功 placement 后，短 output 和非法 member 返回 Err 且 buffer 不变；随后包括原失败 member 在内的所有成员仍正确物化。compile-fail doctest 覆盖活视图下 bases 不能修改。

scale test 用既有签名 CE/CA/CB ELF，通过实际 package self/profile/provenance、Dependency/Namespace/Capability/Deployment 和 NativeLoadPlan check 构成闭包，包含跨成员依赖环。每规模先逐字对照 recipe 与 relocation oracle；时间每规模 3 次，每次 100 批，包含每批一次完整 place 和全部成员物化，取每批中位数。无时间阈值。

| 成员 | image bytes | 修复前完整表比较/批 | 当前比较/批 | debug μs/批 | release μs/批 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 4 | 53248 | 24 | 6 | 5.440 | 1.543 |
| 8 | 102400 | 224 | 28 | 9.906 | 2.705 |
| 16 | 200704 | 1920 | 120 | 20.060 | 5.310 |
| 32 | 397312 | 15872 | 496 | 40.777 | 9.862 |
| 64 | 790528 | 129024 | 2016 | 87.475 | 20.890 |

比较次数由实际调用边界和扫描推导。旧时间来自原独立审计的另一次执行，本片没有作同时旧/新时间对照。当前 host 为 aarch64 macOS、Homebrew cargo/rustc 1.98.1、LLVM 22.1.8；此观测不证明 4096 结构上限可实际部署，也不代替 guest budget。第一次 scale 命令缺少 Cargo/test 参数分隔，exit 1、0 tests；修正命令后 debug/release 通过，原失败日志保留。既有 warning 原样保留。

全部 Rust 构建使用本片独占 `/tmp/scriptos-f5-placement-target`，未用共享 target。结束后校验绝对路径、非 symlink、Cargo tag 和预期项，清理约 520 MiB；小日志保留，共享及其它 agent 产物未动。归档与 receipt 保留完成清理的记录；原 `rm -rf` 被工具自动审核拒绝，没有发生删除，随后使用上述校验后的清理方式。
