# 2026-10-18：为真实 PM 联验补当前 Native21 输入

## 原因与执行范围

handoff第7项需要在实际M1 sealed PM、完整FormalPublication/current tuple下执行新caller。原canonical九根Host入口在显式`source-caller-host` feature下，历史输入为Native101的ABI16产物；其旧`/tmp`目录已不存在。Native17隔离测试代同样早于当前major，且不能把隔离checkout的trust变更移植回main。此前Native21 self-content/corpus重建没有重建完整Boot Source，不能拿它代签当前M1输入。

v1阶段基底 `b0637e32ea5e9fc7ab8585c89404fcfe390a4b6c`，只运行原 `crates/boot/build-m1-machine.py`，不改产品、machine trust、roster、预算或verifier。完整SYSTEM9/NORMAL4原编译链产生当前实际Native ELF、两个local kernel profile、post-ELF manifest与Source、HiveBase image，并执行原13根canonical Stack/SP门。该输出是第7项后续真实角色/身份联验的必要输入，也推进第8项离线producer；它不等于用户态PM接口、Guest、真实transport或M1完成。

公开request位于 `target/evidence/m1-20261018/current-m1-native21-producer-v1/request.json`，120271B SHA256 `ee09c7df7bd21e2f5f5c88a48c50f2ee86f507d3c1a97378dd4aa01c6544c923`；登记710份原producer公开输入。新output与Cargo target在checkout外的 `/Users/lordcasser/workspace/scriptos-artifacts/` 下，名称分别为 `m1-native21-b063-20261018-v1`、`m1-native21-b063-20261018-cargo-v1`，互不包含、禁止覆盖。generation sequence显式选1，由该request传给原producer，未来caller从request/receipt取值，不能从opaque Source反推。

复用原Native101已授权、仍存在的外部角色分离测试key路径，由原producer自行读取并接受原trust checker；agent只核路径存在，未读/hash私钥。Source与raw也只由原producer消费/写入，wrapper与review只读公开请求/回执、manifest源码、ELF和日志，不读/hashopaque Source、raw disk或private handoff。v1按冻结范围不修改trust；其实际拒绝保留。后继测试Boot签名材料缺失另按下节独立子项登记，不沿用v1的无产品改动范围。

## 后续联合边界

新PM联验不能把现有三根fixture的MM actor称作PM，也不能只将Noop publication改名：须复用原canonical九根Source parser/materializer/Ready，进入原稳定raw `FormalRuntimeStorage`/`FormalPublicationState`，再按原resume gate恢复PM的process/thread/frame/stack/SATP。实际Assembler为starts[8]，MM为同Runtime原Ready ledger取得的starts[1]。

原`build_runtime_ordinary_child_for_test`会以Assembler直接Commit后返回Live/Consumed，不能用该返回值测试PM首次Acquire。后继须在原StartPrepare处保留Prepared入口，经过真实Assembler→PM原endpoint typed Permit Move/Receive，再由actual PM Acquire-before-Commit。原backing FnOnce断言inactive，不能直接当active PM物理driver证据；原m1_caller局部Device owner也不等于Runtime固定Device owner。物理23/29是独立HiveBase WorkspaceResourceIdentity，不能用逻辑WorkspaceId替换混域。Source/HS有界Host输入与真实Guest继续分开验收。

## 独立子项：M1-TEST-BOOT-SIGNER-REFRESH-01

原v1 producer的710公开输入稳定，13 roots与Host均编译成功，但prepare-kernels按原trust正确拒绝历史ABI16 fixture signer；RC1 receipt3245B SHA256 `a15a231471ae1b35f8b55e0101059d5ed36c2c481628b86c89dd164d4afe8c68`，原失败不覆盖。当前main的Boot public `16b7d7d09f503191761dbd57b2ed325bebcf255d1637854e4b7723620a19a4b4` 与 KeyId `61105eeb9914af30fde1581ba26b63e9fb275965d8c5c6c17961717e6f6511ef` 是Oct14独立Native18测试身份；本机现有Boot key只有历史路径，未找到其公开配对或当前私钥路径。

沿用人类此前对同类请求的明确授权：“自己创建一个吧，反正测试阶段，而且长期都会是测试阶段”。来源聊天 `01a0fc6f-49a0-7f21-a9ea-3c5234f282c8`，原questionItemId为 `["request_user_input_async","call_E2QxBzIsBoinlyAphRFCzL7y",0]`；review agent提供原human answer envelope，不能把peer自身当授权来源。因此无需再次等待同一许可。

本子项唯一产品范围是`machines/qemu-virt-m1-c3.rs`的TEST_KEY_ID、TEST_PUBLIC_KEY与说明注释。新Boot private只放用户目录0600，由原OpenSSL工具生成/导出public、原producer消费；agent不读/hash私钥。保持Boot roster=1、machine policy epoch=8、provenance roster=2与全部原checker/算法/预算。Provenance复用已在main批准的Native21 fixture signer，因原M1 producer要求外部路径，仅metadata rename到外部用户目录，保inode/mode，不复制/读取字节，不改其公开trust。旧新公开key/id与迁移由public receipt记录。

原`/usr/bin/openssl`是无Ed25519的系统LibreSSL，首次genpkey失败、没有生成private文件、没有产品修改；失败stderr与receipt保留。后继选择已有Homebrew OpenSSL3，不修改原producer或引入弱算法。

验收使用fresh原完整20calls/13roots/17binary/原canonical SP门、packaging完整lib，以及显式绑定这次manifest/Source目录和request sequence的source-caller-host完整lib。只关闭测试签名材料与当前输入前置；不称B/D、actual PM-current、真实Device/Source transport、Guest或M1已完成。后继真实PM fixture仍沿上节既有边界。

新Boot公开key为 `4de9713993357f542443a78f4b06769cf2d49f9d987804228bb573cc4a848563`，KeyId为 `45e0b740a62381a87adc25dc7c557e514ecd3519b062d703072d2a0e9630bf61`（SHA256(raw public)）。public receipt1474B SHA256 `a1502f1af0329ba4c1b95e23188f72307ca1f519304c4e29e7e9c75714214f5c` 记录原OpenSSL3生成/export成功与provenance signer metadata外移，同inode/权限，无byte copy/read/hash。TRUSTED_PROVENANCE_KEYS未变。首次OpenSSL3后wrapper的实际Tool Traceback在generate-key.py:21的comment literal assertion；两条OpenSSL操作均已RC0，regex两次匹配已越过，产品尚未写入。随后只消费已生成public SPKI与private元数据完成登记，没有覆盖或重新生成private。

fresh v2输出/Cargo目录为同一外部父目录下`m1-native21-b063-20261018-v2`与`m1-native21-b063-20261018-cargo-v2`；request120508B SHA256 `e790bc17648a3cf1ed9753121284cc75b82d7a1b3418bab2ee5aa4d772d09249`，710输入仅机器testkey说明/两公开数组改变。原签名链、roster、budget和全部checker保持。v1与keygen的失败记录不覆盖。

### 本次提交的实际结果与剩余门

这是公开测试签名材料的WIP提交，`M1-TEST-BOOT-SIGNER-REFRESH-01`仍为待联合验收，不降低上述验收定义。v2的20个原编译/producer调用全部RC0，包括原prepare-kernels、assemble-source、13根Native、两个local kernel和HiveBase；17个实际binary保留在原output，按各原receipt绑定。710份公开编译输入前后相同。外层receipt4015B SHA256 `193290dc6ac6a76cc3cb12946a0ec4f8bd9a722dbc946a6dff63cc92785134e7`明确整体RC1，`completed`为null。

最终13根canonical Stack/SP门停在system-mm的原sort fingerprint检查：`Native sort proof input changed; re-audit bounds: crates/shared/src/lib.rs`。system-pm已通过，其他11根未执行；这不是已测出的栈超预算，也不能声称13根通过。原Native proof receipt与失败日志保留，无`completed.json`。显式依赖它的完整`source-caller-host` lib未运行，actual PM-current仍未联验。

同一v2原Host binary、同一inputs/prepared/provenance/sequence，仅替换Boot key为历史外部key的负控被原checker拒绝：`M1 raw image rejected: external signing key is absent from the manifest roster`，RC1；stderr283B SHA256 `075b49f986d034ac8430d3f738202007f91e3c638ff0e9901fee8b380980c75a`。该负控与20个成功调用只证明新材料经过原签名检查、旧材料不获信任，不代签完整producer成功。

`cargo +stable test -p packaging --lib --all-features --offline --locked`完整原lib为203通过、0失败、23原ignored、0过滤。实际libtest11876704B SHA256 `7af103bdfb06bb367f9d624d1c3dc082e255526167ae04767fc5a6501d1a0865`；不把lib计数称为package全部binary验收。

原两张sort pin map的只读库存为71个repo声明/65个唯一文件，6行、5个唯一文件漂移：Shared lib（两张表）、memory_service、package_manifest、system_boot及Services assembly_runtime。库存receipt SHA256 `b136ac1dbacb465365d893f9632d2b18abcc62b77b7feb7c9d7258813ba5a75a`。后继独立跟踪`M1-NATIVE-SORT-CLOSURE-REAUDIT-01`：逐项找回原pin对应公开源码，核完整module/type/call闭包及新增completion模块，保原sort counts、descent、unknown recursion/indirect拒绝与预算；不能机械更新hash。随后fresh原完整producer、13根SP和source-caller联合门再验。本提交未修改该verifier，当前输入parent、第7/8项与M1继续开放。
