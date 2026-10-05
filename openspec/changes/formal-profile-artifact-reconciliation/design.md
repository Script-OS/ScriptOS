## Context

D125 要求先构建全部根工件，再生成受审阅的固定 profile；只有与该 source 逐字节相等，才编译内嵌 policy 的 formal boot/kernel，最后组装、签名并验证 raw。原官方失败轮按此顺序拒绝漂移；当时缺口在修复后的生成投影尚未同步。当前投影状态及后续门见下文。

原审计基线 `b4a43c0dce266157a5d133c36be88ce6248eaae7` 下，631 份源码/构建输入全程不变，五根 ELF 与历史 clean C4 链不同。随后 `4b970a93` 的 Native trap 安全边界改变全部十一根的 ELF；两次原生成命令输出相等，完整 diff 为 ROOTS 十一种角色各四个既有摘要字段，共 44 行。没有依据改动 root 依赖、Ready contract、窗口、预算或 wire。各摘要依其对象定义计算：`RootImageBytes` 是规范化加载字节摘要，`PackageRevision` 则绑定完整制品。

当前已核验 profile 进入 ABI11 后再次按原 producer 整代重投影。基线为 `bc5c2f035c5c898486d3db595d186e5e6fdc18b0`，投影前旧源 SHA-256 为 `fbec81e7…`。格式修复后的两次候选和当前已核验源均为 140799 字节、SHA-256 `7b803fb1efa21ca959a67707e5a01241dc5687ddf470db6778e765caa9f668c6`；格式修复前生成的两份 `782420f3…` 输出仅为中间 checkpoint。ABI10 旧 profile 到最终 ABI11 的 ROOTS 差异为 55 个字段：十一根各自 `kernel_abi_revision` 从 10 升至 11，并更新四个派生摘要。格式修复前后额外改变 12 个字段，限 role 6、9、10、11 的 `root_image_plan_digest`、`execution_context_digest`、`package_revision_digest`。这四根的完整 ELF 身份发生变化，十一根的 `RootImageBytes`（规范化加载字节摘要）均保持不变；本文仅记录观测，不推断完整 ELF 变化原因。`PackageRevision` 绑定完整制品。详细身份见[ABI11 重投影证据](evidence/20261006-abi11-reprojection.md)。HEAD 中的 F1 E0624 独立二进制可见性修复属于任务 2.3，不是 profile 修复或 ABI11 投影的原因和验收证据。

## Decisions

1. 实施前重读机器源、D125、原生成器及十一根当前代码/工件来源，冻结修复后的输入和原构建参数。沿官方生成命令两次生成整份 profile，审阅全部差异，再更新唯一 checked source；不安装本轮缓存候选作为长期权威。
2. machine policy、formal boot/kernel、root objects 和 raw 必须在同一构建闭包中对账。保持原代际规则，不引入第二 profile、兼容分支、生成后自动接受或 runtime 配置入口。
3. 使用既有测试 trust anchor 与仓库外 PKCS#8 路径。签名 producer 必须验证其与原 roster 的匹配，不调整公钥来绕过失败；私钥不进入源码或证据。
4. 先完整通过官方门，再用同源 observer 类型与 delivered kernel 的布局/加载内容核对，运行原 C4 consumer harness 新盘和同盘重启；保存角色集合、实际成功回复、提交后 ledger、CryptoReady 和持久 preparation 的直接证据。

## Validation

三轮复验记录及逐轮 RC 见证据文件。首轮在五个文件的 rustfmt 检查返回 RC=1；格式修复后的次轮因旧 checked profile 与新候选不一致，在精确比较返回 RC=1。最终同步后，642 项输入首尾一致，profile 精确比较、14 组宿主测试结果（3666 次通过执行、10 项忽略，执行数不代表唯一测试数）、交叉构建、ELF、调用图、栈预算和 rustfmt 均通过；原 architecture-debt 门仍以 `pid_message_ipc=808/800`、`raw_hpa_gpa=624/610` 返回 RC=1。此为既有 C6/C7 退役阻塞，不得过滤或调高基线。任务 1.3、2.1、2.2 仍开放；关闭仍要求当前输入的完整官方门 RC=0、签名原始镜像经原 kernel 根语义回读、两轮虚拟机 guest 成功及 mount/Head/record 对照。当前没有原始镜像、签名回读、QEMU 或虚拟机验收证据。若后续门发现独立实现缺陷，单独立项并保留失败输入，不混入本项。
