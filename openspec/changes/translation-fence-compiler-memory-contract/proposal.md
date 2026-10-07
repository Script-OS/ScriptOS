# 页表失效汇编的编译器内存合同

## Why

独立审查确认原 HiveBase private/legacy HFENCE 和 SoS legacy SFENCE 的七个 asm block 使用 `nomem`。Rust Reference 明确该选项允许优化器把内存作用与 asm 分开，且假定 asm 不承担同步；RISC-V translation fence 的硬件合同以实际排在指令之前的 PTE stores 为前提。原源码的 publication、撤销与后续清表/scrub因此缺少该指令自身的编译器内存边界。本项是合同与源码共同支持的缺口，未复现当前机器码重排或硬件TLB故障。

审计记录来自 `/tmp/scriptos-translation-fence-compiler-contract-review-20261007.md`；新项固定 parent 为 E9 已推送提交 `44d233e530e85550276f21a2522ecd85f1ffbdee`。原 B3 3.1.10 的映射范围修复独立保留。

## What Changes

沿原七个失效 asm 去掉 `nomem`，保留原指令、作用范围和 owner；明确 compiler memory effect 与硬件 translation fence 的共同责任。核 publication、source close、Drop、runtime release/scrub，以及旧 HS/SoS map/unmap/root teardown/satp switch 的实际调用点。

## Capabilities

`skip_specs: true`。本项消费既有页表更新/失效/回收合同，不改变公开ABI、wire、预算或权限。依据 [Rust Reference options](https://doc.rust-lang.org/reference/inline-assembly.html#options)、[RISC-V HFENCE](https://docs.riscv.org/reference/isa/v20260120/priv/hypervisor.html) 与 [SFENCE](https://docs.riscv.org/reference/isa/v20260120/priv/supervisor.html)。

## Impact

限定四个Rust文件：`hivebase/boot_private_handoff.rs`、`hivebase/mmu.rs`、`sos-kernel/mmu.rs`、`sos-kernel/proc.rs`。正式MP、VS RFENCE、formal runtime与既有SoS CSR write作为正确对照。验证实际LLVM约束、优化RV64产物及HS栈门；host表内容不能证明TLB效果。普通CSR read不批改，legacy shrink的free-before-fence源码排序债务另外记录；本项不打开完整B3/Native M1或运行guest。
