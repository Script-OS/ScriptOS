# M1 final source 的独立 Manifest provisioning 对账

父提交 `e0dd09ce576e7b1e5ac8afa257b6fdba568a2c26`。本片关闭已记录2.3.5：原最终approved encoder必须消费实际三个Catalog selector及Package完整trust输入对独立Manifest的全等关系。仅为host构造输入一致性，不交付运行授权或真实双VM启动。

## 原边界上的修复

原 local bundle、peer endpoint及全部detached provenance校验保持；在它们通过后、source字节发布前，用纯checker沿checked semantic roles选择SYSTEM Package、SYSTEM Assembler、NORMAL Assembler。重新读取actual RootImagePlan/image中的StartupData，三个CatalogBinding全等核独立Manifest；Package epoch和完整有序key rows全等核原provenance policy的canonical preimage。沿原C4的原preimage writer和原StartupData decoders，不只检查signer是否被允许，不增加owner/DTO/预算/kernel编译依赖或新codec。

原source synthetic默认fixture从([1;32],[2;32],146,[3;32])改为其独立canonical Manifest的268B绑定；这修正原正控错误的期待。原source byte layout、detached签名诊断、Native/Kernel/runtime、普通bulk shape及Ready释放代码未改。

## 实际门

| 门 | 结果 |
|---|---|
| 修复前的新Catalog负控 source-v1 | RC101 / 8.912085667s；合法编译/1测试失败，改变独立Manifest store ID后错误返回Ok；202 filtered |
| 最终 source-v2 完整 packaging host | RC0 / 19.475683458s；185通过、18 ignored，fresh=false |
| 最终副本只删除两侧新checker调用loop | RC101 / 3.039022583s；同Catalog负控1失败/202 filtered，helper/tests/fixture全同，错误返回Ok |

本片18 ignored均未单独执行，E14已有单独四ELF门不计为本片执行。final host binary11008840B SHA-256 `106760c727d64e37ed6467446d845a13e4a2c10ebdab172b9ad5e895a74447e0`；单因素mutant10986904B SHA-256 `74395360092d2cef3d582e233c2e1ea015bdf44cecb6aeb70f0472852ba0573b`。原v1测试尚无输出capture，binary10960024B SHA-256 `3371ce208bcf857bc28102ec61a223d518df9f8ff6bdf9d50854f434c001afae`，不冒称v1就是最终单因素副本。共享target host路径已被mutant覆盖；逐门以覆盖前retained副本核身份。

## 对账控制及保留输出

四个新增测试执行22case，400份受控实际输入/输出：每case两完整synthetic bundle、独立Manifest Catalog/trust期待、13份detached attestations及facts；4case额外保留approved source。每case先独立确认13份detached签名对该Manifest epoch/roster和root PackageRevision合法，再执行公开encoder，拒绝原因不借用签名失败。

| 控制 | case |
|---|---:|
| 原同输入、generation7/8正控 | 2 |
| 单独改变Manifest Catalog store/object/byte length/commitment | 4拒绝 |
| 精确重新批准三个consumer plan/image/profile，各四Catalog组件改变 | 12拒绝 |
| Manifest有效epoch改变、有效canonical roster增加unused key，保留旧Package输入 | 2拒绝 |
| 三个selector共同改Catalog、Package共同改epoch/full roster，generation7/8 | 2通过 |

原base epoch1、joint revised epoch2；detached公开signing seed0x53，extra unused key seed0x79，canonical排序且保留原signer。joint重新批准的local gate单独通过。tests使用原synthetic kernel fixture和机器profile/StartupData构造，不是实际两kernel ELF/Native语义admission或生产trust授权。

| actual approved source | bytes | SHA-256 |
|---|---:|---|
| base generation7 | 248576 | `c8d5c6dd567e253328dafefaa54ee534818b3462cc66c9afe7e17047bdeb8d7a` |
| base generation8 | 248576 | `05500ef0faa243f41fdaf9abc5215e7fb3f6ee58ef9bf44909934de03a6f0cbb` |
| joint generation7 | 248576 | `0423b1757b39693f4df641c1d122769fff780b97f09ba98c58f01a7ee3acf422` |
| joint generation8 | 248576 | `345c613eb6b14e2dda350a0f1195aa44b46cf508d1a899191d9e6dec5cf43e25` |

mutant执行到首个Manifest store反例即失败，保留3case/57files；与final相应3case的51份输入（两bundles/Catalog/trust/13attestations）逐字节全同。final672输入与mutant672只一文件调用loop不同；baseline671与final只一原文件修改/一测试文件新增，其余670原输入同。source-v1/v2及mutant、所有失败/argv/env/rawCargoJSON/driver-before SHA/retained outputs均保留。

## 保全与边界

Cargo metadata为latest own target union298files/342783B，不是逐进程trace；external registry/sysroot及原host smoke临时生成文件不是完整hermetic快照。

独立 review 5987 checks/0 failures，逐份复验286份actual retained Ed25519 attestations并读取22case、400outputs及因果副本；未执行Cargo/Rustc/产品/guest，未独立重算BLAKE3。冻结leaf554entries/500files/12315218B；外置freeze149334B SHA-256 `7df1aab79d33b97dc6aae16415b198fad370d1ab06eebabad274dbf40ec91934`。Root核original before/after及retained副本全部mode/bytes/SHA一致。

[固定归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-manifest-provisioning-reconciliation.tar.xz)10056792B SHA-256 `478765af1311d338616adab50db4d1388646ac291e34f57dd135247efa7e8ba3`，3980payload/2997合法hardlinks；manifest SHA-256 `7880f1d0e3940d7ac4d217d01ecd44ed07780758cbebc9e5d22758240d052ef2`。全actual archive members的mode/bytes/SHA及hardlink目标核过，确认inode无重叠后，仅清理本片自有Cargo target587files/214276013logicalB，固定payload清理前后全同，不再追加。

独立审计原记录见[2.3.5拆分](20261007-b1-manifest-provisioning-follow-up.md)。原2.3.3仍须保留两generic mode及SYSTEM RawStore/Entropy合法Secret窄窗口；2.3.4 actual MM释放/退款/Ready、3.1.13 receiver-local Buffer/Invocation/custody/Budget/Audit/deadline/terminal继续开放。最终唯一provisioning、9/4实际Native组合与两实际kernel/source/privatehandoff、整代物理freeze、Wired RPC/ordinary Head launch/guest/login/shell/apps及原2.2/2.3/2.5/M1不勾选。
