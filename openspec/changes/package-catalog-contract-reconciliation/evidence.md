# Package catalog 合同与当前证据同步：依据

## 独立合同依据

- §310 将 catalog Buffer `operation_budget_ceiling` 从 0 更正为 1；`crates/shared/src/package_catalog_service.rs` 的 descriptor 与 `crates/shared/src/system_boot.rs` 的 Package provider policy 均编码为 1。`DescribeLocalWindow` 在 `crates/system-services/src/package_runtime.rs` 的实际 provider 路径消费一次 operation。depth/reserved 仍为 0；borrow/right 与 bulk custody 属不同约束。
- §256 固定 Package heap 接线的 grant policy revision 5 与 ReadyContract v5；§258 固定 assembler heap 接线的 grant policy revision 6 与 ReadyContract v6。权威常量为 `PACKAGE_GRANT_POLICY_REVISION` / `PACKAGE_READY_CONTRACT_DOMAIN` 与 `ASSEMBLER_GRANT_POLICY_REVISION` / `ASSEMBLER_READY_CONTRACT_DOMAIN`，位于 `crates/shared/src/system_boot.rs`。接口 revision、receipt/catalog wire revision仍各自为1。

## C4 出口与本轮证据层级

- 原 C4 最终出口见[post-repair acceptance](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)：记录十一根最终 generation、真实 Package/assembler consumer、同链新盘与同盘重启、故障闭包和实际原 mount。该既有 guest/target 出口并非本轮新跑。
- 本轮逐项复核和日志索引见[2026-10-03 package catalog audit](../poc-to-target-cutover/reviews/20261003-package-catalog.md)及其[证据库存](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/package-catalog-20261003/package-catalog-evidence-inventory.md)。本轮执行类别为 host Cargo tests：14命令、142项唯一通过、0失败、1项 formal Package ELF ignored。606个 raw Write/Flush 快照加 RecoverOpen remount 是 host durable raw COW model，不是 guest/QEMU或物理掉电证明。
- 静态接线由当前源码及上述库存定位：Package Entry 在 Ready 前恢复 journal、校验全部历史闭包、绑定 catalog 并重验 current winners；assembler 同代读取 receipt/catalog全文、核 exact revisions 后持久 preparation。静态代码说明不独自构成运行证明。
- 最终出口为无用户 C4 准备，不表示运行期用户 staging/Promote、Assembly 激活、首用户登录/shell、普通 `/app`/`/deps` 或长期 PKG-1 VERIFIED 已完成；C5 apply 未开启。

## PKG-1 状态行

`plan.md` 的 PKG-1 Status 只修改下述一句；该文件其他并行改动没有纳入本次提交。原状态句为：

> `ACTIVE`（C4包/catalog真实服务实施；4.1–4.5设计门完成，runtime尚未实现）

更新句为：

> `ACTIVE`（C4 无用户 Package Store/catalog 恢复、只读服务与 assembler 准备已通过原出口；C5 用户 staging、Promote 与装配执行仍待实施）
