# B4：原正式帧的 scounteren/senvcfg guest 与 HS 保存

## 实施范围

原 `4.1.3` 已记录这两项 per-local 状态缺口。[RISC-V H 的 CSR 替换规则](https://github.com/riscv/riscv-isa-manual/blob/main/src/priv/hypervisor.adoc)规定二者没有 VS 副本，HS 必须按需要手动交换。当前 formal 路径进入 SYSTEM；NORMAL activation、准确 resume 目标与双 VM 运行仍归原开放任务。

沿原 `BootKernelTrapFrame` 追加 guest `scounteren=0x208/senvcfg=0x210` 与 host `scounteren=0x218/senvcfg=0x220`。原偏移不变，552B 有效字段仍按64B对齐为576B，无额外 frame 或 owner。首次 entry 保存同一 HS continuation 的值；共用 restore 以原 `empty()` 的零值开始 guest。HS trap 保存 guest 值，在调用 Rust handler 前恢复 host 值；返回从同一 record 恢复 guest 值。机器的 `hcounteren`、Device、VMID/G-stage 和授权路径不变。

原精确汇编合同增加16条指令；原 verifier 和128KiB上限保留。实际 RV64 编译执行全部 offset/size assertions。HS-private 字段不进入 bootstrap/Native/wire，公开 revision 不变。另一 local 首次进入后的 host continuation 绑定仍待 activation 事务验收。

## 实际 red → green

新检查核两项 CSR 的 host-save、guest-save、host-restore、guest-restore 八对唯一相邻指令，并核 guest-save 在 host-restore 前、host-restore 在 handler 前、guest-restore 在 SRET 前。每条指令分别删除，或改错 CSR/guest-host及原pending字段偏移，共32个新拒绝控制。

| 实际执行 | 结果 |
|---|---|
| red-v3：保留 producer42 HS ELF、该代原合同、与最终 green 完整字节相同的检查器 | session7629 / `8d0f82`，Root RC0；child RC1，13 tests / 8 missing-pair failures。原 canonical 与旧 metadata 正门通过 |
| green gates-v2：同一检查器、producer43 实际 HS ELF、新合同 | session85472 / `7984fa` RC0；13 tests 通过、32个新反例及24个旧 metadata 反例拒绝 |
| 原完整 HS stack verifier | 同一 gates-v2 RC0；`OK _start 123552`，limit131072 |

red-v3 receipt11424B，SHA256 `6acf2b5ff67636cb56be1f5fca1cea29d0f197fb46976ddc7cf5abdc4a1e1684`。green receipt123580B，SHA256 `a25ce798952e88895c6cf25db71aade36cfda2061a27cad4049c593a50d30f7e`。

保留两次早期失败：inline Python `dc07e5` RC1 是执行前语法错误；gates-v1 session32399 / `5937f1` RC1 是新检查器在 raw numeric AUIPC/JALR operands 中查符号名失败，原 HS verifier 已通过。原检查器、request、日志及产物保留未改；修正检查器后重新做 red-v3 和 green-v2。生产代码/ELF没有因测试错误重建，未重跑已封存 runner。早期 red-v2 的13 tests /8缺口也保留，最终 red/green 使用修正后的同一检查器。

## 原生产构建与磁盘清理

producer43：session95910 / `e951e3` RC0，183.828450792秒。637完整输入前后稳定，Source72 与实际编译输入全等；相对 Source71 只有 `boot_kernel.rs/boot_kernel_entry.S` 两项改变。原20 calls、17工件、SYSTEM9/NORMAL4 的13个 Native root Stack/SP门均通过。

两 current kernel ELF 分别与 producer42、producer41 对应 ELF 完整字节相同；显式复用原 kernel51/bootstrap/restore-prefix 证明，本片没有重新执行这些证明。producer receipt111547B，SHA256 `73d8701af7cf6c2b934985bb596d95de4abb044218ea909c4311d3f0b397dc04`。

adoption/cleanup session13206 / `a1770e` RC0：原调用/include、mandatory Native13和静态门输入/输出核验通过。68实际 host依赖共102276885B按字节/SHA/mode复用既有保留文件，零新 dependency payload；363项 metadata 单独保留。只删除本项自有 T43，移除1600283019B /2713files，所有 protected文件稳定，清理后free26652680192B。receipt842025B，SHA256 `e6524a5dc3e4c04a38038b64b4ce4a2ca4eeea966e2b83e3d088d2f9e29aa6db`。

本片未运行 Rust host suite、QEMU 或 GDB；实际 ELF 的静态门不能证明硬件切换、NORMAL entry 或双侧 Native 运行。

## 归档

archive session15277 / `b599b2` RC0：191新成员、1549 logical payloads、1344 prior references。六个前置归档的 manifest/parts/member 完整bytes/SHA/mode再次核验；本包 gzip CRC/EOF、精确成员集合和 tar零尾通过。Source72、原producer43、最终及失败检查器/日志、pre-edit整文件和实际 terminal记录均保留。factory `machine.raw` 未运行 guest，仅留事实，不收入payload；没有私钥字节。

同目录 manifest1259909B，SHA256 `6bfa4fb1d34da7cf0017c643a189bc7d1eec596c65e7d63297095662902fe816`。唯一 part8874875B，SHA256 `ac4ed65c8369ad194757c4623ccea238c5b495cd15d686772cb176f082de1f13`，低于原40MiB上限。

仅关闭两项 shared supervisor CSR 保存缺口。`4.1.3/4.1/B3/M1` 保持开放；原 protected activation、host continuation跨local绑定、active/resident切换、resume/Device定向、NORMAL Foundation entry及TIME/STIP/RPC双侧实际验收继续沿原任务推进。
