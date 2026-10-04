# Implementation Plan: 有序关机与重启

> 状态：DESIGN HANDOFF READY / runtime NOT IMPLEMENTED。本文件是umbrella plan的逐片展开，不是第二份进度账本。当前只交付架构和实施方案；实施时从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/shared/src/boot_control.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/shared/src/raw_store.rs`
- `crates/shared/src/audit_record.rs`
- `crates/hivebase/src/boot_kernel.rs`
- `docs/architecture/lifecycle/shutdown-and-reboot.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/shared/src/power_control.rs`
- `docs/interfaces/service-protocols/machine-power-v1.0.md`
- `crates/apps/src/bin/power.rs`

## Ordered slices

### I1 — 受权power operation与关闭准入

| 项目 | 合同 |
|---|---|
| 前置 | D138/D139、D2管理grant、既有D99/HiveBase权威 |
| 交付与提交点 | 固定MachinePowerControl受权请求/observe、machine epoch、poweroff/reboot、ShutdownCommitted及deadline、重复查询语义。HiveBase关闭全机新准入，通知两个workspace，loader只协调自身图，PM/原owner执行停止。管理请求先接受，不能等自身退出才回复。 |
| 拒绝/失败/恢复 | 无权/错代/replay不能重复reset；shell exit无power效果；关闭后launch/admission拒绝，已commit业务继续收尾；不新增power daemon。 |
| 必须验收 | T1权限与重复/并发请求、barrier原子性；T3普通受权命令请求和观察；明确哪些fact来自HB，不能信guest payload完成。 |
| 交接给 | I2/I3 |

### I2 — owner停止序及数据关闭

| 项目 | 合同 |
|---|---|
| 前置 | I1、A4、B4、BP3、C4、D4、E/F；H管理op必须settled |
| 交付与提交点 | 按D139顺序停用户/输入、flush必要VFS/Env/assembler、normal Audit业务cut、normal支持/根、SYSTEM业务、SYSTEM Audit业务cut、raw Close/flush，最后剩余根/transport。编制每节点“仍需谁”的停止依赖及exact receipt核验；close收据消费完成前provider活着。 |
| 拒绝/失败/恢复 | Pending管理决定须完成或停诊断，不能Clean混合状态；timeout/未知flush标运行期Unclean/显式失败，原raw fail-stop保持；最终尾部不可迫使已关闭store再打开补审计。 |
| 必须验收 | T1停止依赖无环/错误epoch/reply-loss；T3 typed收据顺序和同盘Closed；T4 provider死亡/timeout/flush失败，T6只按实际Closed与存储完整性恢复。 |
| 交接给 | I3、J1/T6 |

### I3 — 唯一HS reset及命令consumer

| 项目 | 合同 |
|---|---|
| 前置 | I1/I2 |
| 交付与提交点 | 普通power Action提交明确请求；HiveBase核ShutdownCommitted/实际workspace资源收口后唯一执行SRST。终局区分受控Clean数据关闭与运行期Forced/Unclean，原Closed不成为最终reset健康见证。M1 reboot同一machine generation，更新boot slot是另一个流程。 |
| 拒绝/失败/恢复 | 禁止guest直接SBI SRST/特殊测试exit；reset前故障不要求失效store写最终flag；外部harness终止不计受控关机成功。 |
| 必须验收 | T3真实poweroff与reboot后重新认证/同盘数据；T4数据Close后根失败仍保留先前关闭事实且运行报告Unclean，不伪造最终审计；扫描唯一HS SRST入口。 |
| 交接给 | J1/C6、K正式路径 |

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
