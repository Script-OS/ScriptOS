# Machine provenance：独立签名角色，同一generation输入

> 2026-09-13，临时§268：唯一manifest已切v5、epoch 6、必选CatalogBinding和十一根完整profile。
> host发布重验全部十一份provenance；原§96–97的C3工件仅保留为历史证据。

## 这次解决的问题

此前v3 machine digest只固定boot信任输入，root生成器的单key自验及bundle的key ID收集
都不能证明builder获得machine授权。现在provenance epoch/roster成为同一manifest必需
输入，root发布用实际重查的内容revision与该policy验签，生成器不能从命令行另选epoch。

## 唯一输入与两种签名角色

输入仍是同一个compile-time `MachineGenerationManifest`，增加独立、非零的
`provenance_trust_policy_epoch`及1–8项TrustedProvenanceKey。不从boot epoch推导，不允许
空表表示信任任意builder；若generation尚不承载普通包准入，其builder也不能偷偷自建roster。

provenance key ID保持既有`BLAKE3("ScriptOS Build Provenance KeyId v1\0" || public_key)`。
boot key ID仍是D125既有opaque名字；不能因为两种ID的来源不同，就允许同一Ed25519 key
同时签boot与provenance。两表之间任意相同public key或key ID均拒绝，表内唯一；每个公钥
都须通过现有Ed25519解析。provenance表按key ID原bytes严格递增，producer先规范排序，
验证器不悄悄改写输入。签名仍用现有strict verifier，不新增算法或可扩张trust字段。

`MachineGenerationManifest::new`要求完整provenance输入，`validate`复核它，
`provenance_policy()`只返回该manifest已经持有的分量；没有公开的第二份policy构造入口。
`verify`复用VerifiedBuildProvenanceFact，使用所选epoch/keys；expected PackageRevision
由调用方从同一份重新检查的self内容推导。TrustedProvenanceKey只存公钥，key ID始终按
规范域派生，避免编译期输入维护两份同源值。

分量的规范preimage固定为：epoch u64LE、count u32LE、reserved u32LE=0，然后按顺序写入
每项key ID[32]+public key[32]。总长16+64×count，80–528 bytes。无独立magic、wire导入器或
摘要域；它属于完整machine preimage，不是可从磁盘载入的policy page。输出不足时零写入，
成功保留尾部。attestation、签名、private key、source/compiler记录均不进入这段输入。

## 完整machine digest的联合硬切换

当前唯一算法为`SOS.boot-machine-policy.v5\0`，不探测或回退v3/v4。保留原资源、
range、kernel窗口、aperture、attempt及boot roster字段顺序；随后是完整provenance分量、
BootServiceSet policy digest，末尾是独立CatalogBinding的104-byte canonical编码。
CatalogBinding是同一manifest的必选字段，不另设C4摘要算法或可选兼容分支。C4 generation
入口还要求完整十一根拓扑和带显式额度/保底的BootServiceSet v7；通用manifest类型本身
仍可用于其它有界root数量的机制测试，不把QEMU拓扑硬编码进共享摘要。

完整摘要回归独立拼接preimage，并逐项改变catalog的store、object、length和commitment；
host与target直接使用同一算法。当前test machine epoch为7，独立provenance epoch保持1。
信任表显式包含原ordinary测试包builder和SYS测试builder的两个公钥，按key ID严格排序。
Package StartupData必须持有同一完整表和epoch，不能只保留恰好签过某份工件的key。
旧boot测试私钥不可用，本代另建外部Ed25519测试签名输入并只将公钥/opaque ID编入manifest；
它与两个provenance角色公钥均分离。私钥不进入源码或验证证据。

需要联合核对的实际入口：

- `machines/qemu-virt-m1-c3.rs`是当前唯一typed来源，root profile来自旁边的
  `qemu-virt-m1-profile.rs`；catalog bytes保存在`qemu-virt-m1-catalog.bin`，selector在根工件生成前固定。
- `packaging/src/lib.rs`、`boot/src/bin/formal-c3.rs`、`sos-kernel/src/bin/formal-c3.rs`
  都直接引用这份machine source，不各自新增roster。
- `shared/src/machine_generation.rs`固定唯一模型与算法；HiveBase的boot_store/raw_boot/
  formal_start、host raw_image/c3_generation及formal kernel共同消费新digest。
- `packaging/src/bin/build_c3_common/mod.rs`和`boot/verify-formal-abi.sh`必须生成/核对同一
  输入与签名产物，不能只更新raw image builder。

§268已完成全部消费者、十一份attestation与正式签名工件的同源切换，并通过原QEMU
入口门。C3历史工件只作证据，不形成第二套长期manifest或运行期dispatcher。十一根Ready、
实际持久恢复及无用户准备出口继续由tasks 5.7/5.8的独立观察验收。

## producer与admission消费

构建私钥只在外部signing handle/忽略文件中，builder可对输出作临时自验，但发布前必须
按同一machine roster/epoch再次验证。boot signer与provenance signer分别证明自己的public
key命中各自role；不能把root artifact自带的key ID收集起来反向生成信任表。

SYSTEM roots逐个重查plan/image导出的exact RootPackageRevision，再验证对应attestation；
ordinary包仍先联合manifest/原始对象/profile，再求其独立preimage的revision并验签。
两条路径都消费同一个machine provenance policy，返回现有typed fact，不把签名成功当
StartPermit、PackageReady或能力授予。信任epoch更新改变准入结论，不改PackageRevision。

构建依赖保持单向：先固定外部machine信任选择与构建输入，生成不含machine digest的
root artifacts/attestations，再将root内容profile与两类roster组成唯一manifest，随后构建
内嵌policy的formal kernel/boot，最后形成签名bundle与raw image。formal kernel自身hash
和attestation不能反向进入其内嵌的machine profile。

BootBundle每root仍只有plan/context/handle/image四类对象，不承载detached attestation。
因此当前target核对的是boot签名认证的v5 policy和exact内容profile；逐root provenance验签
发生在host发布门，不能声称target重复验证了并未收到的签名。未来ordinary admission仍须
取得完整self与attestation再消费所选machine policy，本轮无用户admission运行证据。

当前正式工件与入口验证结果记入临时§268。唯一raw publisher在原私有AtomicNewFile中
准备并验证31MiB normal store，再与受保护槽原子发布为96MiB完整盘。原离线Open回读和
QEMU入口通过均不等于服务端RecoverOpen或用户admission；C4仍只准备默认normal输入。
