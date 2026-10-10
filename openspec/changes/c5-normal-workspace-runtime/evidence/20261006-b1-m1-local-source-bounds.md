# B1 canonical M1 双bundle backing推导前置

范围：原 B1 2.3 的 bounded source placement 前置。B1 2.2/2.3/2.5 与完整 M1 保持开放。
代码基线：`d46cee7cc979995cca92e11da839b4824fed18e9`。

## 原父 owner 的推导

原 `BootSourceReservation::m1_local_aperture_backings` 复用原 sealed authority、FrameLedger lease 与 `BootSourceApertureBacking`，固定返回SYSTEM/normal两份placement事实。输入只能是canonical parser view，没有调用者自选offset/length；view的完整parent指针和长度须与本reservation的read-only CPU字节一致，foreign同值副本也拒绝。

每个bundle从parser实际subslice以checked指针差取得offset，核exact end不超parent visible。SYSTEM起点固定4096；normal起点必须是SYSTEM的4KiB取整end，normal exact end必须等于parent visible。每个window按4KiB checked roundup，不超过原64MiB单bundle ceiling；完整rounded end在原parent rounded backing内，HPA checked加offset，输出继承同一parent epoch。SYSTEM尾部由canonical parser验证为zero inter-bundle padding；normal最后一页超出visible的尾部来自原完整parent allocation scrub，sealed状态已经撤除可写API。

原 `M1BootSourceBufferSeal::local_aperture_backings` 核stored epoch与原source owner一致，从本authenticated seal重parse唯一M1 view再调用上述推导。原seal此前已核签名、完整outer/两local digest与两份approved实际kernel plan/image。parent/quiesce仍留在原M1 authority；本片没有新增owner、loan状态或release gate。

## 固定输入验证

|命令（完整argv/env见archive logs/*.json）|结果|
|---|---|
|stable cargo test --offline --locked --lib --manifest-path local-source-host/Cargo.toml --features c4-memory-import -- --test-threads=1|142 passed / 0 failed / 0 ignored|
|同一host harness默认feature|128 passed / 0 failed / 0 ignored|
|stable cargo build --offline --locked -p hivebase --lib --release --target riscv64gc-unknown-none-elf --features formal-boot,c4-memory-import|RC0|
|stable cargo check --offline --locked -p hivebase --lib --target riscv64gc-unknown-none-elf|RC0|

两配置合计270 executions / 143 distinct test names；共同用例不重复计为独立case，原始名字在`test-name-index.json`。本片没有失败Cargo run；临时package/lock在首次locked offline验证前同步改名。

新增原reservation测试使用真实host aligned parent bytes、原FrameLedger/authority和canonical codec fixture，覆盖Prepared拒绝、foreign同值view拒绝、实际prefix/4KiB边界/两侧无重叠/zero tail、repeat无新claim、stale authority无字节或ledger effect、parent Drop quarantine且不提前free。该fixture不含已批准kernel工件；独立临时integrated用例则沿原scripted reader、durable commit及signed synthetic9/4 source、有效synthetic approved pairs、M1 seal/retain，核生产wrapper与retain之后的两份backing全等。

## 证据边界与后续

这两份copyable事实只描述物理placement。固定顺序与共享parent epoch不能替代完整VM/workspace/attempt/source/local loan身份；本片没有改变Unused/Borrowed/Closed，没有发布M1 source map、mint本地terminal/fence ack或合法释放parent。旧v1 lease/private presentation/whole-source closure继续拒绝M1。将来借用和每次terminal必须在同一parent owner中核完整身份，不能仅按相同source_window_id/window_bytes接受另一侧关闭。

host harness直接编译原模块；设备completion/read/quiesce为scripted adapters。mapper test中的HPA为synthetic，host hfence是no-op；native kernel record是host shape stubs，native producer仅由真实RV64库编译验证。这里不证明硬件DMA/TLB、M1 private handoff、两VM guest、实际双kernel/完整machine producer或资源freeze。

剩余原B1工作：两侧exact loan与success/rollback/fence联合提交、Unused normal abort、双合法terminal之后parent关闭、retained-parent设备cutover事实、M1 native kernel/private handoff/raw-boot入口、完整producer、资源freeze及seed failure/Ready/guest。

## 可回读归档

[固定输入与原始日志](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-local-source-bounds.tar.xz)：1020380B，SHA-256 `e5ec6d2ab35601730cc75e8a8878ddf00cdc9f1f04d9aa564dbca2226e4c7965`。
266 members / 265 payload files / 6871327B payload；成员与本地逐字节全等，manifest逐文件hash全等。
132 repository inputs / 90 raw depfiles / 251 external hash-only / 3 retained generated / missing0；repository inputs共4794365B，必须与最终product Git blobs逐项join。standalone src/lib.rs cwd和/private/tmp由显式depfile join解析。归档含baseline/final source、authority/progress、临时Cargo package、全部logs/control、input-index与hash-only binary facts，未保留Cargo target或完整外部registry。
