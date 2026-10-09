# B4：正式 HS 帧的 VS trap metadata 保存

## 范围与提交点

这是原 `4.1.3` 的有限状态保存修复。当前正式路径只发布并进入 SYSTEM，NORMAL 仍为 Unpublished；D139 将 NORMAL activation 放在默认上层图，SYSTEM 九根 Ready 不能提供其授权。`4.1.3`、`4.1`、B3、M1 继续开放。

原 `BootKernelTrapFrame` 已保存 `vsepc`，却没有保存相邻语义的 `vscause/vstval`。二者表示 guest 最近一次 VS trap 的 cause/value，与当前 HS trap 的 `scause/stval` 分开；依据 [RISC-V H 1.0 §14.1.2.16–17](https://docs.riscv.org/reference/isa/v20260120/priv/hypervisor.html)。本片沿原 record、首次 entry、实际 HS trap 和返回路径保存/恢复这两个 CSR，没有新增 execution owner。

两个字段追加在原 saved_hvip 后：`vscause=0x1f8`、`vstval=0x200`。原字段偏移全保留，520B 有效字段按原 64B 对齐得到 576B，每个 frame 增加 64B。它们仍为 HS-private 内嵌状态，不进入 G-stage、bootstrap 寄存器或 wire；公开 ABI revision 不变。首次进入清零，HS trap 在恢复 host continuation 前读取 VS CSR，返回从同一 frame 恢复。HS handler 的 cause/value 参数保持原来源。

原精确汇编合同新增相应 12 条指令，verifier 的全指令比较、128KiB 栈上限、host continuation、硬件 guest SPP、hart/VMID/provenance 门均保留。没有接通 NORMAL publication、选择另一 resume frame 或改变 Device route/lease。

## 同一实际 ELF 检查的 red → green

新增检查在两个 CSR × 三个路径核唯一的相邻 CSR/frame 指令对，分别删除每条指令，或改为 HS CSR/碰撞 saved_hvip 偏移；共 24 个拒绝控制。

| 实际输入 | 实际结果 | 边界 |
|---|---|---|
| producer41 的保留 `assembled/boot-formal-m1.elf`，原旧合同与同一新增 test | child RC1，12 tests、6 个 subtest failures；Root 核预期失败的命令 RC0 / `2d2cc7` | 原 canonical ELF 合同仍通过，六处缺口均未找到 exact pair；这是实际 ELF 指令缺口，不是双 VM 运行反例 |
| producer42 的实际新 HS ELF、更新后的精确合同与同一 test | session25635 / `2f20e3` RC0，12 tests 通过、24 个修改反例拒绝 | 静态实际 ELF 检查，不是硬件 context switch |
| 原 `verify-formal-hs-stack.py` 读取 producer42 HS ELF | 同上 RC0，`OK _start 123552` / limit131072 | frame 增长已进入实际构建和原完整调用图；上限未放宽 |

red request/receipt 完整绑定旧 HS ELF：964808B，SHA-256 `a36a10531e3a47e37813a3af280c7e25717ddbe078a2e06079123b93540cf9e4`。Luna 的 WIP source inventory 一度将其写成 Audit ELF；原报告保留，归档中的 `erratum-v1.md` 已按实际 argv 和完整字节更正为 HS ELF。

green gate receipt：121904B，SHA-256 `fab76990366bf42ec18534fb8cb0a0916e1cc5d675ba8ee4314e6f01d9911ac4`。测试删除/替换的是读取的实际指令记录，未改生产 ELF，也未放宽 verifier。

## 原生产构建与保留

原 `crates/boot/build-m1-machine.py` 实际 producer42：session12561 / `2be4a4` RC0，186.58211849999498 秒。637 个完整输入在前后稳定，Source71 冻结字节与原编译输入全等；相对 Source70 只有 `boot_kernel.rs` 和 `boot_kernel_entry.S` 两个编译输入改变。test/汇编合同/ABI 文档分别纳入本片证明输入，不冒称 Rust 编译输入。

原 20 次调用、17 工件和 SYSTEM9/NORMAL4 的 13 个 Native root 栈/SP 静态门全部通过。两个 current kernel ELF 分别与 producer41 对应 ELF 全字节相同，因此显式引用此前各自的 kernel51/bootstrap/restore-prefix 证明；本片没有重新执行这些旧证明，也没有把相同统计值解释为双侧运行。

构建 adoption/cleanup：session35837 / `646d8f` RC0。原调用、include、Native proof、gate 输入/输出均完整复验；68 个实际 host 依赖按字节/SHA/mode 验证复用已保留 payload，363 项 target metadata 单独保留。只删除 Root 自有 `normal-vs-trap-metadata-native-20261010-v42`，移除 1600266134B / 2713 files；固件及所有保留文件前后稳定，清理后 free27207184384B。receipt828316B，SHA-256 `4a86852b56475bbc85dedf65b377bf3ce7ec878531ab1ace7cfef50c910e7484`。

本片没有运行 Rust host suite、QEMU 或 GDB。实际 RV64 编译核对 Rust size/offset assertions；实际 ELF 检查和原栈门是本次验收。

## 可复验归档

同目录 manifest：`20261010-b4-vs-trap-metadata-manifest.json`，1231580B，SHA-256 `d0cb291506716ee0687ab4b886495b775739eb84d8b11b4b16f1731abf2bee46`。唯一 part：8824897B，SHA-256 `531ad50f9fe92299e3271a2349a28b83ae7df851f9cb4ac52405e93fe7b6e3e1`，低于原 40MiB 上限。

归档实际 session39793 / `5fea52` RC0：185 新成员、1521 logical payloads、1330 prior references；五个前置归档均按各自 manifest/parts/member 的完整 bytes/SHA/mode 再核，当前包完整成员集合、gzip CRC/EOF 与 tar 零尾通过。保留 Source71、原 producer42/gates/cleanup、pre-edit 整文件、red 输入/输出和 Luna WIP inventory/erratum。factory raw disk 只保留事实，不收入 payload；没有私钥字节。manifest 的 exclusion reason 沿原模板称其为 “external stopped raw disk”，实际是 producer42 生成、未运行 guest 的 factory `machine.raw`，不构成停止盘或同盘重启证据。

## 仍须验收

这两项 CSR 的保存缺口已关闭，不能据此宣布完整 per-local 状态隔离。`scounteren/senvcfg`、原 host continuation 在另一 local 首次进入后的绑定、active/resident 切换、受权 activation caller、准确 resume 目标和 Device pending/ACK 定向仍沿原 `4.1.3` 处理；真实 NORMAL Foundation entry、双 local TIME/STIP 与双侧 Native pager/RPC 继续原开放任务。F1/F2/BP3 的 SYSTEM scoped ordinary launch 前置仍需交付。
