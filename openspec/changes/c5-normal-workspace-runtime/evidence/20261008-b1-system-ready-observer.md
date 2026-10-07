# B1 SYSTEM9 Ready 保存回复观察门

父提交：`02f1b69f7bc005b6a38223058e8e00c1f8cf15a3`。本片细化原 `2.3-resource-startup` 的实际启动观察；该资源总项、NORMAL 执行、ledger/物理退款与 M1 仍开放。

## 实现与观察范围

新增 `crates/boot/verify-formal-m1-system-qemu.py`，消费一个原 `build-m1-machine.py` 完成目录。先逐项比较当前626个 scoped source、producer runner/binary 身份、实际编译 receipt/dep-info/include、全部36个 post-ELF 输入和签名 raw/source 字节。SYSTEM local kernel include 与 final HiveBase Manifest 的九个 role/digest 必须完全相同；不从服务名称猜 digest。保留 producer 的 `runtime_admission=false` 离线构建标记，不将它解释为当前代码禁止 Native entry。

从交付 ELF 的唯一符号取得 kernel 动态 placement、runtime storage 与 Rust `offset_of!` 导出的 current-context anchor，再解引用原当前 public `NativeTrapFrame`。HiveBase ELF entry 核 `_start`；`_enter_formal_boot_kernel` 只用于实际动态 placement。沿 public ABI 读取 Ready command/digest，保存原 caller frame 与 PC；随后 restore 读取该原 frame 的 Success、零 reply payload 与一次 `sepc+4`。半字对齐 PC 合法，不误拒绝压缩指令后的 `2 mod 4` ecall。

只用硬件断点和读取，无 guest memory/register 写入。PM 必须首发，其余独立根按实际顺序观察；严格要求 placement、九组 request/reply、第九组之后另一次真实 restore、finish，共21个事件。重复/未知/缺项/额外字段、失败路径、非 canonical 请求或回复、错 digest/frame/PC、超时、GDB 非零、QEMU 提前退出、缺结束标记与输入漂移均拒绝。复制 raw 为本次独立 run image，原 raw 不写入；finally 回收本次 QEMU。

源码/制品/firmware/全部绑定 receipt、冻结 verifier/observer/config/GDB commands 和三个工具 binary 身份前后比较。硬件断点改变时序；墙钟耗时是本次记录，不是完整负载或实时期限证明。保存回复和再次 restore 不等于逐账 ledger snapshot、Installed 页计数、Decommit/Release 物理退款、最大批准 Catalog/历史恢复 workload、NORMAL/CryptoReady/登录/app/deps。

## 最终实际门

源码28908B，SHA256 `64fb1aca008d395576e82e40b22812e4ad97d589ad023721f17de058fcea368b`，mode0755。重用前片原 actual-v1：SYSTEM kernel SHA256 `098d0f84a37fb0f0b4e438ab8807844f22ce8aa28cf90083f8281208cb8f021c`、HiveBase `0b700bce6bd5722b044e69368762bbbadfba09e3f17b2f1dad732a393ca20436`、source `5d03eb73bc9ca45087e5c4bf7e638775dffb2a548d7d589024db732388bad8cb`。没有 Rust 产品修改或 Cargo 构建。

最终 `system9-observer-final-v2` 使用 QEMU11.1.1/GDB17.2、RV64 virt/512MiB/单hart、原 firmware 和 block/RNG 两设备，240s 上限。实际 GDB RC0、driver RC0，receipt121.469s（外层122.311s），QEMU 在清理前仍运行、清理RC0，无 timeout/error，全部 watched 身份相同。kernel base `0x5c32f000`，roles `[1,2,3,4,5,6,7,8,11]` 各一次 canonical Ready/Success，并观察其后的 restore/finish。UART 记录原 D121 的256 extents、110 reserved/146 free；这不是最终运行期退款证据。

原诊断40s/45s超时与 v2 的九回复19事件分别保留，不能替代最终21事件门。早期 final-v1 实际通过128.515s，但未固定 config/GDB commands，保留其旧源码与结果；最终验收只取 final-v2。

## 拒绝控制与失败保全

Root 对最终源码执行18项 strict reducer 拒绝、actual embedded observer 的 fake-GDB 正控与15项失败回调控制；覆盖真实 reserved args/command/digest、四个 failure 断点、原 frame status/payload/PC、重叠/重放与过早 finish。七项 synthetic driver 拒绝覆盖 config/GDB commands/observer 漂移、early QEMU exit、缺 marker、GDB非零与 timeout；synthetic 明确不计 guest 通过。实际同脚本1s超时控制 RC124/FAIL，输入稳定，本次 QEMU清理RC0。

原提案、清单624/626的 preflight 错误、cfg 顶层 boot_entry 错误及最终修正保留。依赖保全 v1 把 `/tmp` source 路径与 `/private/tmp` 混用于 relative_to，67项部分副本保持；v2 resolve 后保全69项/125202471B，含完整实际输入、receipt/dep-info/source/raw/firmware。原绝对路径 receipts 不改写；这些是数据保全，不是第二 producer 或任意路径重放许可。

E为 `/tmp/scriptos-b1-m1-resource-workload-evidence-20261008`。同目录 `20261008-b1-system-ready-observer.tar.xz` 保留候选源码/原始日志/控制/实际输入与独立读回；候选冻结和实际 tar 成员 bytes/SHA256/mode 核验以包外交付 receipt 绑定。原固定 E26、foreign WIP 与其他项目 target 保持；本片不产生待清理 Cargo target。
