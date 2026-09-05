# Tasks: poc-to-target-cutover

> 本文件是**阶段级进度索引**；逐任务的状态真值与证据等级在 [`plan.md`](plan.md) §2「任务状态和证据等级」，
> 阶段门与 phase 游标在 [`milestones/closed-world-cutover.md`](milestones/closed-world-cutover.md) §15.2.1。
> 勾选前必须满足对应任务的 Required gates 与 [`../../dev/implementation-guidelines.md`](../../dev/implementation-guidelines.md) §7 完成门。

## 1. P0 权威重置与测试边界（plan §6）

- [ ] 1.1 P0-A 重写权威计划（已完成于本计划重写；plan §6/P0-A）——验证：`docs/architecture/` 与 plan 自洽。
- [ ] 1.2 P0-B 把 VERIFY 迁出生产服务——验证：生产服务无场景分支/模式字节（debt 类别 `production_verify`/`embedded_scenario` 归零路径）。
- [ ] 1.3 P0-C 基线与架构违规扫描——验证：`crates/boot/check-architecture-debt.sh` exit 0（P0 基线 `c581511`）。

## 2. P1 formal ABI 与微内核主干（plan §7；C1 机制闭包）

- [ ] 2.1 ABI-5 Native kernel ABI v5.1（hard cut 门已完成；plan §7/ABI-5）——验证：`crates/boot/verify-formal-abi.sh` 全绿。
- [ ] 2.2 CORE-1 Process/Thread/trap frame（第一轮纵向切换已过 T0/T2/T3；补 T4/T5）——验证：对应 host/cross 测试 + T5 并发矩阵。
- [ ] 2.3 AUTH-1 generational handle table/ExecutionContext/Grant provenance——验证：plan §7/AUTH-1 Required gates。
- [ ] 2.4 WAIT-1 统一 wait core/BootMonotonic/AtomicWait——验证：plan §7/WAIT-1 Required gates。
- [ ] 2.5 IPC-1 EndpointHandle capability IPC——验证：plan §7/IPC-1 Required gates。
- [ ] 2.6 LIFE-1 StartCommit/D90/completion——验证：plan §7/LIFE-1 Required gates；C1 出口锚点（closed-world §15.2）。

## 3. P2 DTB 资源、内存、pager 与受控设备数据面（plan §8；C2 资源与内存机制闭包）

- [ ] 3.1 DEV-1 DeviceHandle/MMIO/DMA/block data plane + single-pass DTB inventory substrate——验证：resource-only QEMU 对账（closed-world §15.2/C2）。
- [ ] 3.2 MM-1 4KiB AddressSpace/ASID/PTE primitive——验证：plan §8/MM-1 gates。
- [ ] 3.3 MM-2 minimal（commitment 四态 + VirtualLayoutRegistry + code/stack ASLR）——验证：独立地址空间 PC/SP/W^X/guard/pager 负向全过。
- [ ] 3.4 PAGER-1 exact PagerBinding 逐 fault IPC；3.5 PAGER-2 anonymous/stack slice——验证：plan §8/PAGER-1/2 gates。

## 4. P3 可信启动、熵、身份、包、装配与双轨执行（plan §9；C3 六根 → C4 十根）

- [ ] 4.1 C3：D90 production caller/published-unpublished final closure → Entropy 真实 root → exact 六根 profile（PM/MM/block/rng/raw-store/Entropy）+ signed bundle/raw image + PM-first QEMU 启动——验证：closed-world §15.2/C3 出口锚点。
- [ ] 4.2 C4：原子加入 Package Store/Identity/Credential/bootstrap assembler + catalog digest + 首个 normal workspace——验证：closed-world §15.2/C4 出口锚点。
- [ ] 4.3 STORE-1/RNG-1/IDENTITY-1/PKG-1/ASM-1/NATIVE-1/WASM-1 按 plan §9 任务规格推进——验证：各任务 Required gates；M1 归属见 `docs/roadmap/milestones/m1.md` §1.1。

## 5. P4 VFS、namespace 与持久数据语义（plan §10；C5 用户闭包组成部分）

- [ ] 5.1 VFS-1/2/3/4 minimal——验证：plan §10 各任务 gates；M1 验收集第 7 条。

## 6. P5 workspace env、stdio、terminal、focus 与 shell（plan §11；C5）

- [ ] 6.1 ENV-1/STREAM-1/TERM-1/SHELL-1 minimal（FOCUS-1 属 M1 外）——验证：closed-world §15.2/C5 出口锚点（InteractiveGateReady → admission → session → ControllerReady → seat attach）。

## 7. P6 workspace stop 与整机 power（plan §12；C5）

- [ ] 7.1 POWER-1/2/3 单 workspace 形态——验证：durable flush + BootSessionClosed 证明 clean 关机（M1 验收集第 10 条）。

## 8. P7 剩余安全与资源服务（plan §13；M1 外为主）

- [ ] 8.1 IDENTITY-2/AUDIT-1/DEV-2/NET-1——验证：plan §13 各任务 gates；开窗前核对 M1 外归属与 deferred 触发条件。

## 9. P6 rehearsal 与 P8 收敛（closed-world C6/C7；plan §14）

- [ ] 9.1 C6 cutover rehearsal：T0–T4/T6 + D121 资源矩阵全过、旧断言→新测试覆盖映射无缺口、生成切换删除清单、回滚演练——验证：closed-world §15.2/C6 出口锚点。
- [ ] 9.2 C7 原子 production cutover + FINAL-1 删除 POC 兼容面——验证：唯一 runtime 世界；M1 验收从正式启动路径全绿；debt 对应项为 0（closed-world §15.1/C7）。
- [ ] 9.3 FINAL-2 权威文档与可复现手册——验证：plan §14/FINAL-2 gates（全链接无死链、干净 checkout 可复现构建/运行/恢复）。

## 10. M1 收敛门（跨阶段；`docs/roadmap/milestones/m1.md` §3.1）

- [ ] 10.1 必需全量 + 最小切片任务的 M1 适用证据门（T0–T4 + T6 + D121 资源矩阵）全部通过；Deletes 债务类别计数归零；验收集 1–12 逐条有可观察证据——验证：`docs/roadmap/milestones/m1.md`「M1 收敛门」。
