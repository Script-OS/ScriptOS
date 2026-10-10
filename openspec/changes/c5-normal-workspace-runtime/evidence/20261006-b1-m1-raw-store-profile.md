# B1 M1 RawStore 编译与工件闭包

## 同一输入与边界

本片沿原 B1 2.2/2.3，补齐真实 RawStore target 的 M1 编译和完整工件入口。一个 authority-free `M1RawStoreRootBuildProfile` 保存同一 checked 九 caller policy 与实际 provider/Audit/Package/Assembler 四角色值。const constructor要求角色非零互异；业务域按数值排序，三个 boot binding 按实际角色排序，domain/mask从原 semantic caller 行派生。没有第二张注册表或最终 kernel 摘要。

原 `c3_profile` 生成唯一 `pub const PROFILE`；原 target 必需 include 该生成源，并从同一 PROFILE 选择两个原 role 守卫、boot3/provider9、9×64=576页 staging 与 M1 Ready v6。原 Receive boot authorizer、stream ticket/replay/abort/commit/scrub 状态和单 owner 保留。Ready使用原 common/resource preimage的新域结果，再绑定provider role及全部九行caller/domain/mask；原C3/C4 Ready v4/v5独立保留。200字节显式LE元数据由导出 static与原linker KEEP留在既有readonly/NX load；producer要求唯一symbol、精确size、ALLOC且无WRITE/EXEC的.rodata section、唯一flags4 load及整200字节相等。元数据受原Native source/provenance批准，不独立授予authority。

原 package/artifact owner核对同profile的ELF、Ready、576页精确staging linker tail、原五handles与两个一页Bulk；M1 SYSTEM本地RawStore index5/object23及Audit+Block依赖明确。执行context使用实际provider role。后置checker只从完整checked9/4 topology重发源码作逐字节对照，不参与pre-ELF输入。原Native parser与ABI whitelist未改。

## 最终验证

Git基线 `a91ac252734e0a4387bc19a36915267ad7304705`。归档含完整argv/controlled env、原日志、toolchain/hash、187份仓库输入及实际生成源码。

| 验证 | 结果 |
|---|---|
| stable 1.98.1，shared默认lib | RC0，240 passed / 0 failed / 0 ignored |
| shared `boot-handoff,raw-store-format` lib | RC0，354 / 0 / 0 |
| packaging完整lib | RC0，159 / 0 / 12 ignored |
| 原C3/C4实际ELF用例与新M1实际ELF用例 | RC0，2 / 0 / 0 |
| pinned nightly-2026-07-20，原Native target/linker/codegen，C3/C4/M1三配置 | 均RC0 |
| 七Rust scoped rustfmt、两OpenSpec strict、diff check | 均RC0 |

shared配置有重叠，不合计唯一用例数。源码roundtrip实际编译执行并逐字节回读200B metadata；后置测试使用完整13根typed topology结构fixture，覆盖末位NormalEnvironment domain/mask、实际provider/Audit角色和源漂移。它不验证真实13根工件、MM/grants或物理预算。

实际三ELF来自最终源码。同生成源被M1 cross build include；fixture实际四roles为77/83/19/41，九domain顺序为90/10/70/30/50/20/80/40/60，mask18由原ReadObjectRange/BeginObjectPut operation集合计算。实际完整artifact测试覆盖全部200字节变更、四roles、全部九domain及九mask、缺失/重复/错误size symbol、nonALLOC/WRITE/EXEC section、可写load、GNU OSABI、错误Ready/容量、C3/C4/M1交叉拒绝；所有负例通过。

| 实际ELF | bytes / SHA-256 | plan / image / mapped bytes |
|---|---|---|
| C3 | 519120 / `7228ea23688c19f67838e64121c8d5249c25beee16ac9cc243859551033a98da` | 640 / 753664 / 1458176 |
| C4 | 604344 / `88ab45bbf22841ec720d0dfc223d511a7391c12265df4b69b295d8fcc61d64f4` | 640 / 823296 / 2576384 |
| M1 | 605192 / `1a222eef3f5d55fc851a3d54e86c2d23ea08733cc8f1a55d831c2c7ce126a0c3` | 640 / 823296 / 3891200 |

三套各五份plan/image/context/handles/provenance均保留。M1 eight mappings、Secret scratch2535424 bytes、stack524288 bytes，staging bounds精确576页；Ready为`0427dae349a6e441a983bb6f17e3e340aa0655a6343cecdc10b30184ce3cc589`。C3/C4 ELF whole SHA较bb6不同，未宣称二进制等价；原Ready、grant、0/256页及布局检查通过。所有数值是这些测试部署的真实工件事实，不是正式M1资源freeze；沿原public signing fixture seed0x7d、测试source/build记录及workspace9/generation7，不代表唯一全机provisioning或guest批准。

## 失败与修正

首轮packaging只因新test使用错误EntryContractId import和mapping字段名编译失败，原源码/日志保存；改为startup_abi和relative_offset后完整159通过。首次实际M1被新section flags==2检查拒绝（`logs/actual-raw-elfs` RC101，错误为`Package(Root(InvalidRawStoreBuildProfile))`）：LLD原.rodata还带MERGE/STRINGS/GNU_RETAIN，200B值本身正确。新section门改为检查ALLOC及无WRITE/EXEC，仍要求精确readonly load和全部metadata，新增权限负例保留。

随后原Native ABI门拒绝GNU OSABI3：该nightly的`#[used]`产生GNU_RETAIN并使LLD更改OSABI。保留失败ELF/源码/日志，改用`#[no_mangle] pub static`和原linker KEEP；最终OSABI0及唯一200B symbol保留。原ABI门没有放宽，wrong OSABI3仍由UnsupportedElfFlags拒绝。linker说明同步M1容量，最终三配置已重建；中间注释修正前后相同ELF的比较收据仅属于该中间阶段。最终完整packaging及实际两用例重新通过。

## 归档与磁盘

[固定归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-raw-store-profile.tar.xz)：1454772 bytes，SHA-256 `a1ca6458a181faf3d391e2732c29c714ad6ad80a5dea4ef16a3df33e8cc83781`；401个文件成员，含400个indexed payloads（14572401 bytes）及成员索引，全部size/hash读回全等。外层收据不入归档，避免自引用。187份仓库compiler/Cargo/target/linker输入共5650751 bytes、110份depfile、884 external hash-only输入、四份实际生成source输入，missing=0。原nested Cargo测试会删除临时crate；以独占TMPDIR/观察器在原cleanup前保全main/lib、Cargo与lock。相对src depfile以nested owner和最近的先前目录创建时间解析，原cwd、时间与snapshot/hash均记录；macOS tmp别名按canonical路径处理。编译输入与八份产品源码、四份spec/plan快照逐字节核对。

Luna最终只读QA确认新profile/Ready/artifact边界、readonly权限门、原Native ABI与linker注释修正，无剩余发现；未运行Cargo或修改代码。自有host/cross Cargo target已删除，993 files、425091126 logical bytes、437825536 allocated bytes（unique inode，约418MiB）。其他agent目录未触碰；清理时磁盘约32GiB可用。

## 仍开放

B1 2.2/2.3/2.5保持开放。唯一真实provisioning/source approval、实际roles与MM client/grants逐字段对账、九域正式预算、ordinary/normal issuer与transport、九/四根及两kernel、source lease/handoff、seed failure consumer、完整启动及guest均未由本片交付；测试role77不能替代真实机器role/MM授权。没有提高原formal债务基线或把host工件检查当作运行时通过。
