# B1 2.3-sealed-source-projection：复用原 sealed parent 的本地投影

固定父提交 `01f52300c02e1642641e2a183878fa78f3a8297e`。产品只改原 `boot_store/m1.rs`（37 insert /36 delete）：在同一 move-only immutable parent 内存放两个原 canonical backing 值，替代冗余 source policy。保留原 durable/current、实际双 kernel pair 与整源验证；mutable access 消失后仍用原 parser 和原 reservation factory 再取得一次 sealed canonical facts。该启动期额外一次 parse 明确保留，不宣称完全消除启动解析。

后续 presentation/backing/materialization 先拒绝 parent release 和 Closed local loan，并核原 epoch、Sealed journal 与 FrameLedger `owns_boot_extent`；materialization 从完整九元组得到 offset/length，checked conversion/addition 后借用同一 parent 的精确 slice。没有 borrowed-reference cache、第二 source owner、global registry 或 caller 可自报的 trusted facts；publication、typed fence/terminal、quiesce 和 exact parent release 保持原实现。

## 原消费者控制

Luna 使用原组件 host helper 和相同转发 parser counter，对固定父提交跑两种双侧关闭顺序：每项实际 `0 pass/1 fail，exit101`，三轮 SYSTEM+NORMAL 的 presentation/backing/materialization 组合读取额外触发 **24 次** direct whole-source parse。Root 对冻结同一最终 helper source 重新执行九项（Luna九项日志保留为补充），各实际 `1 pass/0 fail，exit0`：两种 real publication/typed close 顺序、完整双 kernel pair gate、签名源 approval/plan/image drift、错 namespace/pair substitution、SYSTEM先关闭/Unused先abort、SYSTEM失败+Unused peer、原 physical reader/immutable parent。最终两个热消费控制额外 parser count 均为 **0**。

对照值来自原独立 fixture 的 `M1BootSourceView::parse`，在 counter reset 前取得原 pre-seal epoch；逐项比较完整 identity、digest、physical backing/range 和两个原 bundle bytes。两个 consumer 控制另注入原 journal stale epoch 与 Quarantined state：三种 cache consumer 全部拒绝，source bytes/physical stats 不变，恢复后才成功；原双 publication/独立local Closed/最终释放控制继续真实执行。

counter 仅在 helper 的 direct `m1.rs` parser 入口转发同参数/结果，不是所有 shared parse/hash 的总计，更不证明 guest deadline。完整 helper、正反日志、argv/env/exit、fixture inputs、counter/oracle/probe diff 均归档。最初 missing-import、错误 exact filter 的零测试，以及 independent oracle 修正前的日志仅保留为 excluded attempts。helper device production prefix 仅有一个 host Err 类型注解，其 cfg(test) 沿用前片旧夹具，本九项没有执行这些旧 device tests；不宣称 helper 全文件等于01f。原 M1 fixture test 只有额外 input-byte capture。repo 产品 device 不变。

## Native 与 canonical HS

Native `scriptos-rv64.json` 的 formal+C4 库 build 和 default lib check 均 exit0。canonical HS 用原 `riscv64gc-unknown-none-elf`、原 linker、panic/stack-size/outliner flags 和 actual Cargo JSON artifact；完整栈最大 **123584/131072**（余量7488），原11项合同测试通过。该数字是全 `_start` 链上界，不能与 Native PIC target 或旧 artifact 混用。

- Native HB rlib：3915796B / SHA-256 `a5c24e305aa05d94ae02685f56276d8ecccc08b7b6e732c69bdcd5317856e079`。
- canonical boot 实际依赖 HB rlib：4368378B / `6dbffd6b14586bd00745e2c8084797085c301c1712c2e286d1a4df9fdeff5a2b`。
- canonical ELF：924144B / `c3dcb4d6aa613cdbb18512813a64b932546ccba4b5385b02459f2dd4b78387a6`。

每项 build 完成即捕获 actual artifact、raw `.d`、repo source inputs 和 Cargo JSON；未改 repo inputs 与固定父提交逐字节相等，唯一产品输入等于本次最终 m1.rs。30份 host `.d`（missing0）只是 final target-state，external inputs hash-only，不是 process-level read trace；helper lock 的32个非自身 package identity tuples 与原 lock 匹配，不宣称 feature dependency arrays 全等。

本片只关闭 `2.3-sealed-source-projection`。每页 RootImagePlan/Image digest/packing、资源 startup、actual producer、B4 NORMAL activation、2.5 seed-failure 和实际两 guest 验收继续独立 Pending。证据冻结后仅清理本项自有 Cargo targets，887 regular files，删除前 395603968 allocated bytes（约377MiB），具体两目录沿 cleanup receipt；不保证 APFS shared/snapshot 物理回收量。

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-sealed-source-projection.tar.xz)：7799460B / SHA-256 `ad9550e7586a5bc60175694dbb38a8c3c7153c27b2acb776ea611d7e82c37ba7`；851普通成员/850 payload/52459813B，全部member及manifest严格回读相等。归档内report为封存前draft，本文件记录归档hash。
