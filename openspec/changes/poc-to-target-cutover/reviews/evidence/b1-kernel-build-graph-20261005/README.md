# B1 kernel 构建与批准：固定输入

本轮是静态 review 与规格修订。基线为 `53e1c6263efa6d2fc8f37c0f91cf34f02e95946c`；
[归档](inputs-and-results.tar.gz)包含 24 份该 Git tree 的源码/规格输入、只读依赖清单、
四份修订后合同、精确合同 diff 和本轮文档检查的 argv/exit/stdout/stderr。
[清单](manifest.json)记录每个成员的字节和 SHA-256；[独立 QA](report-qa.json)核固定
Git bytes/mode/blob、档案与直接链接。输入不是整个 workspace 的可构建快照。

当前 C4 preimage 不含 kernel ELF revision，构建无环。确认的是新 M1 全代批准与旧编译方式
的组合缺口，以及原 ELF revision 对归一化 pair 的批准缺口。修订仍在原 B1 2.2/2.3 中；
两项没有勾选。topology v3 的 actual pair 批准尚未实现，source/slot/control v2 字段布局不变。

本轮没有 Cargo、RV64、产品 tests、签名、QEMU 或 guest 运行；OpenSpec strict 仅验证 change
格式，diff/link/hash 检查只验证文档与输入记录。未访问实际测试私钥、未触碰实现方 worktree。
Luna inventory 的条件性循环判断经 Root 源码复核，不把未来假设写成当前 C4 runtime 故障。
