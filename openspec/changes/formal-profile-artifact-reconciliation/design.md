## Context

D125 要求先构建全部根工件，再生成受审阅的固定 profile；只有与该 source 逐字节相等，才编译内嵌 policy 的 formal boot/kernel，最后组装、签名并验证 raw。官方门当前按此顺序正确拒绝漂移，缺口在修复后的生成投影尚未同步。

本轮基线 `b4a43c0dce266157a5d133c36be88ce6248eaae7`，631 份源码/构建输入全程不变。当前根 ELF 与历史 clean C4 链相比五根不同；其中部分差异仅为非加载符号，但它们仍是原 producer 消费的完整工件，不应以 SHF_ALLOC 相等跳过原 profile 绑定。两次原生成命令输出相等，完整 diff 仅位于 ROOTS 中五个角色的既有 digest 字段。没有依据改动 root 依赖、Ready contract、窗口、预算或 wire。

## Decisions

1. 实施前重读机器源、D125、原生成器及十一根当前代码/工件来源，冻结修复后的输入和原构建参数。沿官方生成命令两次生成整份 profile，审阅全部差异，再更新唯一 checked source；不安装本轮缓存候选作为长期权威。
2. machine policy、formal boot/kernel、root objects 和 raw 必须在同一构建闭包中对账。保持原代际规则，不引入第二 profile、兼容分支、生成后自动接受或 runtime 配置入口。
3. 使用既有测试 trust anchor 与仓库外 PKCS#8 路径。签名 producer 必须验证其与原 roster 的匹配，不调整公钥来绕过失败；私钥不进入源码或证据。
4. 先完整通过官方门，再用同源 observer 类型与 delivered kernel 的布局/加载内容核对，运行原 C4 consumer harness 新盘和同盘重启；保存角色集合、实际成功回复、提交后 ledger、CryptoReady 和持久 preparation 的直接证据。

## Validation

原失败轮及本轮双次生成候选保留。修复后以完整官方 RC=0、signed raw 原 kernel semantics 回读、两轮实际 guest 成功和原 mount/Head/record 对照关闭此项。仅源码、host、类型 ELF 或旧 guest 成功不关闭当前链。若后续门发现独立实现缺陷，单独立项并保留失败输入，不混入本项。
