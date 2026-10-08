# 首次进入的原 owner 边界

固定输入为已推送的 `83ef24eb515a56a9194b95cab74ff788fdedffaf`。`BootPrivateLocalHandoff::commit_formal_kernel_entry` 在唯一 decision hart 上 prepare G-stage activation，再由原 execution record 完成 Published→Entered；失败时 abort 原 activation。成功路径消费同一 token，由 `GenerationGStageShootdownAuthority::commit_initial_activation` 调用原 `mp::commit_local_gstage_activation`，先执行 memory fence 与 VMID-scoped HFENCE，再提交 active/resident 状态。返回 record 内嵌 frame 以后，汇编才安装 hgatp。

原首次 entry 以 `0x120` 写 HS sstatus：SPP=1、SIE=0、SPIE=1，既有 hstatus.SPV=1 配合 SPP=1 使首次 SRET 返回 VS，之后允许 HS STIP；SPP 字段自身不编码 VS。guest vsstatus 保持 D126 的独立 exact 初始状态。后续 trap 根据硬件来源恢复 VU/VS，不借首次固定 SPP 重定义运行期返回身份。

改动仅替换错误的说明，不增加 fence、结构或版本。验证核完整上述调用链及两份 CSR 状态，保留失败零回退和单次进入条款。当前实施状态与验收记录由 tasks 和 evidence 持有；普通 launch 与真实双 VM timer 验收不在本项。
