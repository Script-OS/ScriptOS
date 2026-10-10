# B1 RawStore 业务域消费迁移

## 合同与实际 consumer

本片实现原 B1 2.2/2.3 已记录的 stream/boot policy 耦合修复。原 `RawStoreObjectPutStreamTable::new` 从 boot role/domain/mask 表建立业务槽；M1 的三个 SYSTEM BootRoot caller 无法代表九个业务 domain。现在 constructor 接收 `&[RawStoreDomainId]`，要求非零 store、严格数值升序互异域、长度恰等于 slot 数及原16上限。内部可清除的 `Option` domain slots 和原 ticket/replay/stale/abort/commit/scrub 生命周期保留；table scrub 关闭绑定，payload 仍由原 arena/联合 owner 清理。

实际 `RawStoreServiceOwner::new` 使用 `RUNTIME_PROVIDER_DOMAINS` 创建 stream table，原 `authorize_request` 继续使用 boot bindings 和原 origin/current_sender、subject、issuer、workspace、role、operation-mask 门。C3 provider 域为空、staging 0页；C4 provider 四域仅从原四行 bindings 的 domain 字段派生并数值排序，原 boot 表、mask、Ready、grant 及256页不变。原16上限更名为 `RAW_STORE_PROVIDER_MAX_DOMAINS`，没有兼容别名或 wire revision 变化。

`M1RawStorePolicyProfile::domains()` 从同一 checked 九 caller policy 直接投影数值排序域，可用于 pre-ELF 值输入，不依赖 final kernel topology。九槽 host 用例直接消费非单调策略 `[509,731,211,907,103,613,307,809,401]` 的投影 `[103,211,307,401,509,613,731,809,907]`，以原 for_test Fresh admission 验证9×64页 arena的域隔离、chunk、单域 abort、冲突、未绑定域和退役拒绝；测试 policy 的 mask=1 与 for_test 不代表实际 ObjectPut grant。

## 固定验证

Git 基线为 `110e996afde31eeb5aef4fdb4823fdbba296f8ec`。五个最终 Rust 文件、四份 spec/plan、187个仓库 compiler/Cargo/target/linker 输入已保全并与当前源码逐字节核对。完整 argv、controlled env、toolchain/hash、源码与原日志在归档。

| 最终验证 | 结果 |
|---|---|
| stable 1.98.1，shared 默认 lib | RC=0，238 passed / 0 failed / 0 ignored |
| 同工具链，shared `boot-handoff,raw-store-format` lib | RC=0，351 / 0 / 0 |
| 同工具链，packaging lib | RC=0，157 / 0 / 11 ignored |
| 原 `formal_raw_store_elf_is_classified_and_revalidated`，真实 C3/C4 ELF | RC=0，1 / 0 / 0 |
| nightly-2026-07-20，原 Native target/linker/codegen，C3和C4 cross build | 均 RC=0 |
| scoped五文件 rustfmt、B1/umbrella OpenSpec strict、diff check | 均 RC=0 |

两 shared 配置有重叠，不合计唯一用例数。原五项 stream ticket/replay/abort/scrub 测试和 boot 拒绝矩阵保留并通过。初版 runtime 测试350 passed/1 failed，新的未知域负例 `op99/gen20` 在原 Fresh admission 中返回None；只将 fixture 改为合法unknown op20及同域冲突op15，再完整复跑351通过。初版源码/失败日志保留，生产 predicate 未放宽。最终 C3/C4 cross 再构建 ELF 与初版逐字节相同。

既有实际 ELF 用例扩展同一 C4 artifact builder/profile和交叉拒绝门，保存两套 plan/image/context/handles/provenance。C3 ELF519120 bytes、plan640、image753664、mapped1458176；C4 ELF604344、plan640、image823296、mapped2576384。原 parser精确检查staging linker bounds为0/256页，八个mapping、两个private block Buffer、存储Secret classes、初始五handles和Ready v4/v5检查均通过。Mapped bytes是这两份测试部署工件的总量，不是M1九域预算freeze。provenance沿原public fixture seed0x7d、测试source/build记录及workspace9/generation7/stack512KiB，不代表真实machine approval。没有运行guest。

## 保全与磁盘

[固定归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-raw-provider-domains.tar.xz)：1526256 bytes，SHA-256 `2a95347aa88e9ff0593f8da092b6b915603f50d8c86d339221335ac4e801f5a6`，383个文件成员，含382个indexed payloads（12733295 bytes）及成员索引；全部size/hash读回全等。归档不含本外层收据，避免自引用。

保全187个仓库输入5599928 bytes、105份depfile、884个external hash-only输入和两份实际生成的profile源码，最终missing=0。原packaging测试会删除临时crate；为完整保全编译输入，以独占TMPDIR重跑同一完整lib，并在原cleanup前保存两份源码与Cargo文件，结果157/0/11不变；depfile的相对src路径按原嵌套crate cwd解读，macOS /tmp→/private/tmp正规化，映射单独记录。其余Cargo binaries只留size/hash，实际两个ELF和十个完整工件部件保留。

Luna只读四Rust的policy/actual consumer/状态边界review通过；独立归档QA为0项发现；187个输入、5份源码、4份进度快照、全部成员与清理数字再次全等，提交前HEAD/index CAS已核对。自有host/cross两个Cargo target及空generated-root已删除，共946 files、396499686 logical bytes、426434560 allocated bytes（unique inode）；清理后磁盘约50GiB可用。其他reviewer/项目目录未触碰。

## 仍开放

B1 2.2/2.3/2.5均保持开放。真实M1 RawStore ELF与九域Ready/资源freeze、唯一provisioning逐字段对账、普通SYSTEM issuer、ordinary/normal grants和transport、两kernel/九四根启动与seed失败、source lease/handoff及guest未交付。本片没有消费三项SYSTEM boot投影为九槽表，也没有扩大原boot authorizer。
