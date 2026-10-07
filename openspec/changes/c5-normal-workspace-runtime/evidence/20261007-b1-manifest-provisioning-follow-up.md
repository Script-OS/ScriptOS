# M1 final source 的 Manifest provisioning 对账后续项

记录父 `a2459ff5aa90322639365edf2a3f0730f2519590`。独立 review在E14固定候选发现原2.2/2.3最终source对账缺口。本记录在E14交付后独立提交，不混入NORMAL4/必要启动下界片，不新增owner/预算或编译依赖。

## 已确认 Catalog 输入遗漏

`encode_approved_m1_boot_source` 核两侧实际root/kernel、拓扑和detached provenance，但没有把 SYSTEM Package、SYSTEM Assembler、NORMAL Assembler 的 StartupData CatalogBinding 与独立 `MachineGenerationManifest::bootstrap_catalog_binding()` 全等比较。原公开正控的三个selector为([1;32],[2;32],146,[3;32])，独立canonical Manifest是268B且三个digest亦不同；E14原host日志该正控仍ok。SYSTEM组合只核本地两个selector相等，NORMAL组合另收Catalog，不能代替最终全机对账。这是输入一致性遗漏，不是已证明guest越权。

## 待行为确认的 Package trust 对账

最终encoder按Manifest trust核detached签名，但未核Package StartupData的epoch/完整canonical roster对同独立Manifest全等。本地SYSTEM组合核其调用者keys不能替代公开最终encoder的对账。需用Manifest有效changed epoch/unused extra key roster，同时为其重新签有效detached attestations、保留旧Package selector，证明该一致性拒绝路径。

## 最小验收

沿原public final reconciliation，在批准source字节发布前解码三个实际Catalog selector并全等核Manifest；Package的epoch与每个canonical key row全等核同Manifest。沿原semantic roles/StartupData decoders，不复制DTO、policy来源或authority。

同输入正控与两generation sequence保留；四Catalog组件各自独立改变Manifest、保持root/kernel/签名不变的负控；跨侧改selector但精确重新批准plan/image/profile/provenance的负控；valid independent epoch及unused extra key roster、detached签名仍合法的负控。保留原local/peer graph/实际kernel ELF门。真实完整唯一provisioning/kernel pair/source/handoff、物理freeze、receiverbulk/guest/apps总项继续开放。

独立只读原报告 `m1-source-provisioning-review-v1/root-catalog-trust-review-v1.md`，4400B SHA-256 `b380c96545a88b813524589e3487dd61c3a006c2ce215a40b5f4c1609361ba54`；无新Cargo/rustc/test或产品执行，Catalog行为依据owner已保留host日志。实现任务已阅读原publicencoder、Manifest及StartupData接口核实静态遗漏，trust行为负控尚未运行。
