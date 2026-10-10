# B1 2.3-kernel-receipt-identity：原 kernel receipt 身份消费修复

## 交付范围

固定父提交 `6bda10999b83fc0410bab8a3bfad665248f60737`；窄子项先登记 Pending，再修改产品。只关闭 `2.3-kernel-receipt-identity`，整体 `2.3-kernel-identity` 与 B1 2.2/2.3/2.5 继续开放。

原 HiveBase `KernelBootstrapReceipt` 由唯一原 constructor 捕获原 lease 的完整 `M1LocalSourceIdentity`，原 receipt digest 升到 v4，Some 加入 120-byte canonical tuple，None 明确加入 zero120；VM kind 非零防止两者别名。原 Bound predicate 移到 receipt，execution record 委托同一方法，保留原 attempt、slot generation、epoch、local digest、policy、resource、inventory、operation floor 与 sequence 全部核对，并增加完整 Some/None 与 tuple 全等。没有用局部 digest 替代 outer source/VM/workspace/bounds。

原 private mapper 从同一 opaque source capability 只观察 copyable 身份；原 kernel finalizer 在 preflight 比较该身份与当前 presentation lease，再由原 constructor 和摘要保留。没有新增 loan/closure 权利、owner 或 registry。当前原 kernel profile 仍只准入 single-kernel；prepare 在 bundle 解释前显式拒绝 Some，未增加 M1 route factory 或解除任何 NativeNotAdmitted。原 physical workspace/root/VMID/hart 与 PTE/fence/rollback/parent release 流程不变。

## 因果控制与最终验收

| 控制 | 结果 |
|---|---|
| 固定旧 receipt/原 execution-record matcher + 原 canonical Bound Some，SYSTEM/normal | 2 tests，0 pass / 2 expected fail，exit 101 |
| 修复后 default receipt/hash/Bound 与 original pure planner gate | 4 pass，exit 0 |
| 修复后 C4 原模块完整 host harness，`--test-threads=1` | 148 pass，exit 0 |
| 实际 ScriptOS Native HiveBase formal-boot+C4 release library build | exit 0 |
| 实际 ScriptOS Native HiveBase default library check | exit 0 |

最终 **152 executions / 148 distinct test names**，四个定向用例在 C4 再跑一次；Native build/check 不计测试执行。host stable 1.98.1，Native nightly-2026-07-20、`targets/scriptos-rv64.json`、`json-target-spec`/build-std，原 `panic=immediate-abort`/`emit-stack-sizes`/`jump-tables=no`；独立自有 host/cross targets、jobs2、incremental0、64MiB compiler stack，最终测试 locked/offline。两份私有 host lock 除自身 package 外的32个 dependency tuples（含29个 registry packages）均与仓库 `Cargo.lock` 的 version/source/checksum 精确相等。

旧代码两反例使用精确提取的原 receipt struct/impl 与 matcher，test-only execution-record wrapper 只有 receipt 字段，不能当成 Native execution owner。最终 host 精确提取原 receipt/predicate/hash helper 和完整 effect-free profile/planner region，逐项字节相等；源、ledger、reservation、platform、private mapper 直接编译原模块。三种 kernel import shape 与 device/hart/HS 适配仍是 host stubs。新测试验证 None/None、两侧 Some/Some、双向 Some/None、semantic tuple 漂移、原十种 binding/sequence 拒绝及九个 hash 坐标；SYSTEM offset 仅 canonical4096，独立 offset 漂移只测 normal。Some gate fixture 的长度与 bundle digest 精确，但零字节故意不是 bundle，只证明解释前拒绝，不证明正向 authenticated M1 preparation。原 aligned-table mapper 测试观察两側 exact capability 身份在 close 前后保持、single backing 为 None。

完整实际 Native 库编译覆盖生产 finalizer、receipt constructor/hash 与 execution delegation。保留 `libhivebase.rlib` **3688606B / SHA-256 `c1a174e7b831146a902f77b8fb229fc0c9f3b04aed701e11d2379f6f97bc3bdb`**；它不是 standalone boot ELF 或 guest execution。第四 cfg(test) gate fixture 增补后生产 Native inputs 未变，初次 control 后 metadata 与最终生产字节精确相同；不声称 process-level read trace。

## 证据与排除控制

[Archive](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-kernel-receipt-identity.tar.xz)：**1611748 bytes / SHA-256 `431dc53197534731626fa1ff1f6fdf109ee51ce1cb4ae082e7c6848a6183761b`**；345 普通成员 / 344 payload files，12020481B；逐文件 manifest 与 archive bytes 全部回读相等。保留窄 Pending、固定旧五个源码、设计/QA、最终三份源码、CLI argv/env/exit/log、两份 harness/lock、9 项 exact extraction 核对、原 Native rlib、98 raw `.d`、110 repo inputs（107 未改精确 join 父提交、3 owned source 随最终 commit 逐项回读）、739 外部 hash-only facts、missing0。私有 harness 相对 source 以 Cargo artifact/package basename 与精确 manifest path 关联；其他多个有效 cwd candidate 必须 bytes 相等，不声称唯一 cwd。

开发期控制均保留且排除最终计数：初次私有 generate-lockfile 选择8个较新缓存版本，之后恢复仓库锁并重跑；metadata offline 缺已锁定 derive dependency，随后 metadata 下载；一次错误 baseline filter 跑0项；一次全量重跑遗漏既有 serial 参数，三个原 reservation 测试因共享物理 globals 的地址/counter/Busy 竞争失败，恢复原 serial recipe 后148项全过。两次 capture 脚本问题分别为 baseline/final 相对路径歧义和 nocapture expected-panic test name 统计。上述不称产品 red，不靠产品修改掩盖；原日志和锁保留在 `excluded-before-root-lock` 与 `development-metadata-errors.md`。真正 red 是精确旧 matcher 的两侧 Some/None 遗漏。

Luna 只读 QA 独立核对最终日志、计数、registry lock 与测试源码 hash，没有发现具体矛盾；其报告明确未独立重算全部849个 input hashes，不扩大其证明范围。

## 剩余原 B1 边界与磁盘

正向 authenticated M1 planner、Manifest 批准的 logical→physical workspace/root/VMID 路由、实际 kernel pair、唯一 local loan、原双 VM composite kernel/resident/inventory/source terminal、Unused abort 与 parent release 仍在整体 `2.3-kernel-identity`/2.3。完整唯一 producer、NORMAL4、资源freeze、DMA设备/guest运行未交付；本片不改预算、限额或兼容路径。

Native rlib 和 raw `.d` 保留后删除本轮自有 host/cross targets：368/499 files，共 **421920768 allocated bytes**；此前因 host lock 重跑删除初次自有 host target **148893696 allocated bytes**，合计约544MiB。没有清理其他 agent 目录。cleanup receipt 在 archive 中。
