# Machine provenance：独立签名角色，同一generation输入

> 2026-09-09，tasks 4.3。当前完成规范输入分量和验签消费corpus，尚未切换完整machine digest。
> 新取舍按用户授权记入临时§96；C3 v3生产工件不由本设计文档改写。

## 当前缺口

唯一`MachineGenerationManifest`目前只固定boot epoch/TrustedBootKey roster，
`SOS.boot-machine-policy.v3\0` preimage不包含provenance policy。
普通包host检查已能验证完整self与detached签名，但epoch/keys仍由调用方提供；
root生成器的临时单key自验也只证明签名自洽，不证明命中machine信任输入。

`c3_generation::provenance_signing_key_ids`现在只parse并收集key ID。该观察不能替代
machine roster下的逐root typed验签。这里记录的是下一联合迁移的缺口，不把该函数局部
改成另读环境变量、公钥文件或生成器自报的allow-list。

## 唯一输入与两种签名角色

目标仍是同一个compile-time `MachineGenerationManifest`，增加独立、非零的
`provenance_trust_policy_epoch`及1–8项TrustedProvenanceKey。不从boot epoch推导，不允许
空表表示信任任意builder；若generation尚不承载普通包准入，其builder也不能偷偷自建roster。

provenance key ID保持既有`BLAKE3("ScriptOS Build Provenance KeyId v1\0" || public_key)`。
boot key ID仍是D125既有opaque名字；不能因为两种ID的来源不同，就允许同一Ed25519 key
同时签boot与provenance。两表之间任意相同public key或key ID均拒绝，表内唯一；每个公钥
都须通过现有Ed25519解析。provenance表按key ID原bytes严格递增，producer先规范排序，
验证器不悄悄改写输入。签名仍用现有strict verifier，不新增算法或可扩张trust字段。

目前`MachineGenerationManifest::check_provenance_policy`验证原manifest，再检查上述
独立输入，返回无权威的`ProvenanceTrustPolicy`分量。它不是第二manifest，不改变原
`policy_digest()`；调用这个helper不能声称旧C3已绑定新roster。`verify`复用
VerifiedBuildProvenanceFact，使用policy所选epoch/keys；expected PackageRevision必须由
调用方从同一份重新检查的self内容推导。

分量的规范preimage固定为：epoch u64LE、count u32LE、reserved u32LE=0，然后按顺序写入
每项key ID[32]+public key[32]。总长16+64×count，80–528 bytes。无独立magic、wire导入器或
摘要域；它属于完整machine preimage，不是可从磁盘载入的policy page。输出不足时零写入，
成功保留尾部。attestation、签名、private key、source/compiler记录均不进入这段输入。

## 完整machine digest的联合硬切换

迁移目标为`SOS.boot-machine-policy.v4\0`，不支持v3/v4运行时探测或回退。保留既有完整
资源/range/kernel窗口/aperture/attempt字段顺序及boot roster；在boot roster之后、
BootServiceSet policy digest之前加入上述完整provenance分量。boot表的既有顺序也作为
machine事实保留，不在本次修改其opaque ID规则。每一项key与epoch都直接进入同一个
canonical算法，不能只在host侧另算一个未被target消费的“完整digest”。

此时provenance字段必须成为同一manifest构造器/validate/policy_digest的必需输入；当前
分量helper不能成为生产调用者独立选择第二份值的入口。切换前仍需完整host corpus证明
全machine摘要对epoch/roster敏感、无自引用，且host/target使用同一字段算法。独立分量的
bytes测试不替代这个验收。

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

4.3仍需补全machine摘要corpus、root发布检查及host/formal/raw三方联合证据。本轮实现
的policy分量和实际ordinary验签测试不代签这些尚未完成的步骤。
