# [P1] 实际 HiveBase M1 启动入口误选 single-kernel policy

当前 checkpoint：`3ae678dd3d34ded985904559ac8020eab34b45ec`。确认需要修复；归原 OpenSpec 2.2/2.3 的 actual machine-consumer 接线，以独立有限子项记录，不混入 E20 offline producer，不重开 E19。Root 没有修改产品/spec/tasks 或执行产品。

触发条件是向 `start_formal_with_dtb` 传入一个合法 complete M1 Manifest，并使用原 formal-boot/c4-memory-import Native 配方。native entry 在 `formal_start.rs:6` 进入 `raw_boot::start_formal_generation`，后者调用 `publish_formal_generation`→`acquire_authenticated_source`。

第一处阻断位于 `crates/hivebase/src/raw_boot.rs:137`：source acquisition 无条件调用 `BootMachinePolicy::from_manifest(manifest)`。`crates/hivebase/src/boot_store.rs:225` 的原构造合同明确只接受 SingleKernel，遇 `m1_boot_topology().is_some()` 立即返回 `InvalidPolicy`。错误发生在 protected device activation/admission、slot/control读取、M1认证控制与WRITE/FLUSH之前；后面的 `policy.is_m1()`→`acquire_m1_authenticated_source` 无法由这条 actual native调用到达。错误沿 RawBootError 返回，在实际 entry 输出失败并 halt。

第二处独立阻断位于 `crates/hivebase/src/boot_private_handoff.rs:1898`：专用 `prepare_m1_and_install` 同样调用 C3-only `from_manifest`。即使首处入口选择修复或已有retained M1 source传入，本 method仍在提取topology与任何本地kernel preparation前返回InvalidBacking。修首处不能闭合第二处。

现有 `from_m1_manifest` 是正确的受限M1构造入口，先拒绝SingleKernel，再调用同一完整Manifest validate、resource/trust/c4-memory-import等准入；无需放宽C3 guard。`boot_store/m1/tests.rs:734` 的 `manifest_selects_hard_format_and_both_placements_before_device_admission` 对同一Manifest明确写了 C3 constructor拒绝、M1 constructor接受的paired control。当前该构造在HiveBase生产caller中的消费缺失，现有测试直接从正确M1构造开始，不能证明两个actual消费者已接线。此处是静态源证据，没有重跑这些tests，也没有guest复现。

最小修复边界：在actual source获取入口依完整typed Manifest选择现有C3/M1构造，并让专用M1install消费M1构造。选择由独立machine input决定，不能探disk header、root count或环境变量决定运行profile。保留原两种构造的相互拒绝、全Manifest validate、resource digest、trust roster/epoch、c4 feature、protected I/O顺序和既有M1 owner/lease/materializer/publication合同；没有新增runtime owner、registry或备用启动模式的必要。

验收必须覆盖same合法M1 input从两处actualconsumer不再因C3 guard失败、SingleKernel control及wrong-kind拒绝、缺c4/漂移Manifest仍拒绝，并确认formal Native编译包含实际修复调用。可用同最终source回退旧selector的因果对照；typed controller tests和新helper自身测试不能代签actualcaller。完整资源freeze、实际WRITE/FLUSH/publication、双kernel nested stack、boot配置M1接线、guest/M1及普通app链继续独立开放，修两处不等于系统已经可登录。

目前checked boot config仍构造SingleKernel。本finding不声称当前C3启动失败，也不否认原M1 authenticated control/PTE/materializer机制存在。它确认把后续M1 Manifest交给现有actualHS入口时必遇错误构造拒绝；因此原机器consumer任务需要这个有限修复。

源文件指纹、准确片段、native cfg和已有paired control见root-source-proof-v1.json。Root仅进行读取与写本ignored审查leaf；无Cargo/rustc/build/test/driver/guest或Git/index mutation。

独立Luna再次确认上述两处实际调用与严格构造合同；7个source文件和HEAD在其采集期间稳定。已有M1 typed control测试从正确构造开始，没有覆盖native raw acquisition顺序或production installer。独立记录见independent-selector-inventory-v1。
