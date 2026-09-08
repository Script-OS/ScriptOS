# Machine provenance：独立签名角色，同一generation输入

> 2026-09-09，tasks 4.3。唯一manifest已绑定完整v4摘要，host发布逐root验签。
> 决策与验证见临时§96–97；历史C3 v3工件保留为证据，新generation整体重建。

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

当前唯一算法为`SOS.boot-machine-policy.v4\0`，不支持v3/v4运行时探测或回退。保留既有完整
资源/range/kernel窗口/aperture/attempt字段顺序及boot roster；在boot roster之后、
BootServiceSet policy digest之前加入上述完整provenance分量。boot表的既有顺序也作为
machine事实保留，不在本次修改其opaque ID规则。每一项key与epoch都直接进入同一个
canonical算法，不能只在host侧另算一个未被target消费的“完整digest”。

provenance字段已成为同一manifest构造器/validate/policy_digest的必需输入；完整摘要测试
独立拼接全部字段，证明epoch/roster改变摘要，并保留分量边界测试。host与target直接使用
同一共享算法。当前测试machine epoch从4升为5，独立provenance epoch为1，roster显式
采用既有formal测试builder公钥；私钥沿原测试构建流程提供，不进入machine source。

需要联合核对的实际入口：

- `machines/qemu-virt-m1-c3.rs`是当前唯一typed来源，root profile来自旁边的
  `qemu-virt-m1-c3-exact-seven-profile.rs`；下一个generation沿同一来源链更新。
- `packaging/src/lib.rs`、`boot/src/bin/formal-c3.rs`、`sos-kernel/src/bin/formal-c3.rs`
  都直接引用这份machine source，不各自新增roster。
- `shared/src/machine_generation.rs`固定唯一模型与算法；HiveBase的boot_store/raw_boot/
  formal_start、host raw_image/c3_generation及formal kernel共同消费新digest。
- `packaging/src/bin/build_c3_common/mod.rs`和`boot/verify-formal-abi.sh`必须生成/核对同一
  输入与签名产物，不能只更新raw image builder。

只有全部消费者、root attestation检查及正式签名工件对账同时迁移才算接线完成。C3历史
工件可保留为证据，不据此引入第二套长期manifest或兼容dispatcher；也不因完成4.3就提前
启动Package/Identity/Credential/assembler新root，exact十一根仍受4.5联合设计门约束。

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
因此当前target核对的是boot签名认证的v4 policy和exact内容profile；逐root provenance验签
发生在host发布门，不能声称target重复验证了并未收到的签名。未来ordinary admission仍须
取得完整self与attestation再消费所选machine policy，本轮无用户admission运行证据。

本轮正式工件与运行回归的具体结果统一记入临时§97。4.2完整装配identity及4.4持久发布
仍是独立开放门，4.3闭合不授权提前启动新root。
