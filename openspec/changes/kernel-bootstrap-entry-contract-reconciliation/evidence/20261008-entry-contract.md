# 首次进入说明校正 — 2026-10-08

固定 parent：`83ef24eb515a56a9194b95cab74ff788fdedffaf`。独立入口 census：`/tmp/scriptos-root-b4-bootstrap-doc-debt-inventory-20261008-v1`；上一项的 E/F/STOP/archive 保持封闭。

## 核对

1. `boot_private_handoff.rs:1312` 的原 `BootPrivateLocalHandoff::commit_formal_kernel_entry` 核唯一 decision hart，prepare 原 G-stage activation，执行 record 的单次进入，再 commit 同一 activation；record 进入失败先 abort。
2. `device_gstage.rs:188` 的 `commit_initial_activation` 重查 exact root/VMID/hart 和空 active/resident 状态，调用原 MP fence，然后提交 active/resident 与 Published。
3. `mp.rs:382` 的 `commit_local_gstage_activation` 检查真实在线 hart 与非零 VMID，执行原 `fence rw,rw` 和 `hfence.gvma x0,a1`。entry assembly 在此 owner 返回以后才写 hgatp；不再声称汇编在写 hgatp 后执行另一次 fence。
4. `boot_kernel_entry.S:51` 的 `0x120` 是 HS SPP=1、SIE=0、SPIE=1；D126 的 guest vsstatus 初态独立不变。后续 trap 的硬件 VU/VS 来源保存与恢复条款保持原文。

## 验证

本项只替换 ABI v1.1 的原首次进入段落；产品 Rust/assembly 字节保持 parent。限定 `git diff --check`、本项全部本地链接与 OpenSpec strict 验证通过。最初 strict 验证因缺少 `.openspec.yaml` 的 `skip_specs: true` 拒绝，补齐文档项配置后通过；未增加 spec 副本或放宽 validator。实际命令、返回码与固定输入摘要由本项只读交付记录保留。

不运行 Cargo/QEMU、不新增镜像 unit tests；无新增编译残留。此项不声称真实 TIME/STIP、普通 SYSTEM launch、NORMAL 激活、登录、shell 或完整 M1 通过。
