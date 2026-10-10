# B1：QEMU SYSTEM Entropy 的 M1 局部制品

本片完成原 B1 2.2 中的 SYSTEM Entropy artifact adapter。基线产品为 `e7b7589a`，审计文档父提交为 `ad942891`。它接入原 Entropy producer/revalidator，没有新增 seed profile、注册表、MM authority 或服务 Ready 域。B1 2.2/2.3/2.5 仍开放。

## 契约与修改

- 原 `entropy_root.rs` 继续持有 plan/image/context/handles/provenance、三页状态和源窗口；其 private builder/revalidator 只参数化依赖 mask。新 `c3_system_boot::build_m1_entropy_root_artifact` 在解析 ELF 前要求 SYSTEM-local index6 对应的 image object27，并在返回前调用完整 M1 revalidation。
- runtime、context 和 revalidator 从原 authority-free `QEMU_VIRT_M1_ROOT_ROLE_IDS` 取实际 Entropy role7；原 C3 七项 role 数组本来就是此表的前七项投影。此入口限定当前 QEMU 机器，不接受自报或任意重排 role。最终完整 machine/source 仍须核对实际九/四根与 MM/grants。
- 原 checked M1 local-root 合同要求 seed 直接依赖 Audit bit2，Entropy 还要求 RNG bit4，因此新 artifact 的 mask20；原 C3/C4 仍为 RNG-only mask16。两侧 artifact 与对方 revalidation 入口互拒。M1 还要求 object27、零 argv、NoEnvironment，以及原 EntryContract/无 provisioning。
- Entropy 的 MM 操作只有 `AcquireBulkBufferWindow`。M1 SYSTEM 对应 row 与原 C4 service payload 同为 MM interface v3/op-set，故复用 `c4_entropy_ready_contract_digest()`、原五 handles、原 publication policies 与一页 `WriteTransferred` 源窗口。M1 **MM 的完整 local Ready** 仍须使用原 M1 client roster 合同，不能用 C4 MM Ready 代替。
- runtime 新增 target 编译门：`m1-boot` 必须同时选择 `c4-memory-import`。源获取、DRBG、Random Receive/terminal/buffer、重试与失败处理均沿原逻辑；Native ELF parser、linker、mapping/security whitelist 未修改。

## 实际执行

所有 argv、受控 env、原日志和 exit 位于归档 `logs/`。host 固定 stable 1.98.1；cross 固定 nightly-2026-07-20、原 `scriptos-rv64.json` 和原 Entropy linker。均 locked/offline、incremental0、jobs2、自有 target；host test stack64MiB。继承的 SCRIPTOS、Rust wrappers、encoded rustflags 和 target override 清除，仅保留显式 fixture inputs。

| 执行 | 结果 |
|---|---|
| `cargo test -p packaging --lib -- --test-threads=2` | 161 passed / 0 failed / 13 ignored |
| `cargo test -p scriptos-system-services --bin scriptos-entropy --features m1-boot,c4-memory-import` | 原 runtime 7 passed / 0 failed / 0 ignored |
| 显式 `--ignored --exact` 的三 ELF complete artifact 用例 | 1 passed / 0 failed / 0 ignored；三组各五部件保全 |
| C3、C4、M1 三种原 target/linker release build | 3 次 RC0 |
| `m1-boot` 缺 `c4-memory-import` 的 target build | 预期 RC101，准确命中新 compile_error |
| 三 Rust 文件 scoped rustfmt、两个 OpenSpec strict、diff check | 全部 RC0 |

原 full packaging 的通常 ignored 语料没有因此全部执行。新两个 fixture test 覆盖完整 M1 合同、旧入口互拒、错 object 在 ELF 之前拒绝，以及缺 Audit/RNG、多余边、错 role/Ready、MM revision、clock/random-provider publication、源 mapping/Bulk budget 和 provenance 漂移。MM revision 负例重算 handle-plan digest 并重新取得 canonical publication policies，避免仅因旧 hash 拒绝。循环变体不是独立 test function。

本片没有非预期 Cargo/test 失败。Luna 草稿在源审阶段修正 private role 参数、M1 返回前 revalidation、测试 import 与 publication 覆盖，尚未运行 compiler 的草稿不当测试失败。Root 首次进度编辑用了不存在的 umbrella 文本锚点，已按实际证据链接修正；`editing-note.json` 保留该工具错误，不算产品失败。

## 真实 ELF 与资源

| profile | ELF bytes / SHA-256 | plan / image / whole mapped bytes |
|---|---|---|
| C3 | 117160 / `3e96b053edf868e4042bae62f61ee7a1ed9fa92b6006f84bf25fa5e31e845dab` | 576 / 86016 / 163840 |
| C4 | 117424 / `ac47034708942442f592bc48745029951169254c134ae093322d9f832fa48c62` | 576 / 86016 / 163840 |
| M1 | 117408 / `84177924d78f80b55e76dedd6451b2ee3b8c5a9c11732599413b490fed40ae43` | 576 / 86016 / 163840 |

三种 ELF 均为 SysV OSABI0，经过原 Native/RootElf gate。各有七个 mappings、64KiB Secret stack；DRBG state 和 source scratch 各一页 SystemSecret，control 一页 Ordinary。五 handles、一页源 Bulk 的数量、权限及 ownership 保持原规则。

`elf-load-facts.json` 直接读回 C4/M1 的五个 PT_LOAD：virtual/memory/flags 和所有加载字节逐项相等（text76930 bytes、rodata1276 bytes、三个 zero-file 4096-byte 区）。两份 **whole ELF 不相等**；各自 PackageRevision 仍批准 exact whole ELF，分别为 C4 `34bc36464497a5a9d87409d07adcd24b964bbc6d63649578686a300406fe2d13`、M1 `dbad82278b3db00de7c58f3012a4730c5f72e7e2dfc698af3d17303e2a920e40`。映射、handles、source profile 与服务 Ready 的同值由实际 artifact test 核对，不以 whole ELF 等价为前提。

C4/M1 服务 Ready 同为 `50ca7465749af4b857837e09a0f75010aa0ba9db8f1d37deeff5df871b19fa37`；C3 为 `79a618e05cd14706be464df09f69b3a7d170303026c41241134b44b037251b38`。

实际 artifact 部署沿原测试 policy：workspace1/generation1、identity/charge revision1、公开 SigningKey seed0x80、原合成 source/build/provenance 记录与 trust epoch7。fixture unit 另用公开 seed0x89 和 workspace9/generation7。这些只证明本片 ELF→局部制品闭环，不是唯一机器批准、真实正式资源 freeze、crypto source/build 审批或 guest 启动。

## 归档与清理

[执行与输入归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-entropy-artifact.tar.xz)：1,237,516 bytes，SHA-256 `f2cdbf8ab761defb2621956057a99119bbc6c2000a580957211059089d875f96`。382 个普通文件成员，381 个 indexed payload，共9,682,408 bytes；长度/哈希全部读回相等，无重复或路径穿越。外层本文不入归档，member index 不列入自身。

保全 183 个仓库输入（5,538,112 bytes）、115 份 depfile、3 个实际生成 Rust 依赖、3 ELF、15 complete artifact 部件及各自 facts。嵌套 Cargo 的生成输入在原测试 cleanup 前保全；884 个 external 路径只存 hash，unresolved0，不声称全外部 hermetic 快照。工具版本/哈希、运行和 capture 脚本、原基线、最终源码和三份进度投影保留。

归档读回后只删除本轮两个独占 Cargo target：1029 文件/唯一 inode，462,279,053 logical bytes / 465,215,488 allocated bytes（约444MiB）。清理后磁盘可用28GiB。清理收据记录“写入收据前的中间归档”读回，最终归档包含收据并另有上面的 SHA；这两个阶段不是同一 archive hash。其他 agent target 未删除。

完整九/四根 producer、唯一 provisioning、actual kernel pair/source/handoff、普通调用者与 normal transport、seed failure consumer、资源矩阵和 guest 仍归原 B1 与后续 change。此片不勾选原大项，不证明 M1 登录/shell/应用运行完成。
