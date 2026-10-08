# Kernel bootstrap 首次进入合同校正

## Why

独立 review 确认 bootstrap ABI v1.1 的首次进入段落存在两处漂移：把 owner 的 VMID fence 写成汇编在 hgatp 之后执行，把 HS SPIE 写成零。原 G-stage activation owner、首次 entry assembly 与 D126 的 VS 状态边界须分别核对，不能据错误说明增加第二次 fence 或修改正确的中断策略。

## What Changes

只校正首次进入的 owner/fence/hgatp 顺序和 HS SIE/SPIE 描述，明确 HS 与 guest vsstatus 的边界。独立登记并验收，不混入已交付的 B4 timer 产品切片。

## Capabilities

`skip_specs: true`。消费既有 G-stage activation 与 D126 bootstrap 合同，不改变 ABI revision、wire、权限、代码或资源规格。

## Impact

产品文档限于 `docs/interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md` 的原首次进入段落。按原源码调用链、限定 diff、链接与 OpenSpec strict 验证；不新增镜像测试、不运行 Cargo。完整 F1/F2、B3/B4 与 M1 继续开放。
