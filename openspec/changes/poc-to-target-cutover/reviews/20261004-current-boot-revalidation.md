# 当前源码正式启动链复验（2026-10-04）

当前源码的官方构建链**尚未完成**：`verify-formal-abi.sh` 在十一根工件生成后，于 checked profile 精确比较门返回 RC=1。确认一项 **P1：修复后根工件与 checked profile 未同步**，已建立 [formal-profile-artifact-reconciliation](../../formal-profile-artifact-reconciliation/proposal.md)，PROPOSED、5 项任务未实施。产品源码、机器 profile、原 task 与架构文档未修改。

这不是当前 guest 启动失败的观察；本轮未生成签名 raw、未运行 QEMU。10 月 3 日历史链的十一根 Ready/同盘重启证据仍成立，但不能覆盖当前工件。登录、shell、普通应用及 `/app`、`/deps` 仍沿既有 C5/M1 任务交付。

## 按 task/spec 核对

| 项 | 权威/task | 本轮实际结果与边界 |
|---|---|---|
| BR01 | D125 构建闭包；umbrella 5.1 | 原官方命令锁定 stable 与 nightly-2026-07-20、原 target/codegen/linker，独立 Cargo 目录、offline；631 份当前源码/构建输入冻结，前后无漂移。包含既有 kernel/legacy Net WIP，不能称 clean checkout。 |
| BR02 | 原 formal host 前置 | default 与 C4 配置共 13 组 lib 运行，3525 次 passed、7 次 ignored、0 failed；这是跨配置执行次数，不是 3525 个唯一测试。脚本内原 stage harness/sort 自测分别 3/5 项通过；未执行 ignored cases。 |
| BR03 | Native ABI/工件前置 | contract probe 与十一根当前 Native ELF 都已构建；到 profile 门为止的原 cross checks 通过。后置的 formal boot/kernel、完整 ELF/调用图/预算/debt 门尚未执行，不能把前缀概括为“完整正式门通过”。 |
| BR04 | D125 exact profile 比较 | **P1 已确认**：checked SHA `c620fc87905694e505c2be577ddfc7bbc0285c19bceaf49ebc784f303a7b1dd0`，原门打印 mismatch 并停止。两次沿原生成器/原参数的候选均为 `a25872c1621cfc3243d06339f88784a368c2eb14ee8ec686b0407b26d89d3b3d`，140799 bytes；不属于随机生成漂移。原门临时输出由其 EXIT 清理，留存的是随后两次独立候选，不伪称恢复了被清理的文件。 |
| BR05 | root/profile 字段闭包 | 角色 6/7/9/10/11 共 17 个 digest 字段改变；其它六角色及 profile 其余字节相同。Ready contract、依赖、initial handles、窗口、预算无变化。不得只手改 Entropy digest 或放宽比较门。 |
| BR06 | 完整工件与加载内容区分 | 与历史 clean C4 工件逐项比较：6 根完整 ELF 相同，5 根不同。RawStore/Identity/Credential 仅非 SHF_ALLOC 的 symtab/strtab 改变；Entropy 的 `.text` 改变；assembler 的 `.text`/`.rodata` 内容及大小、三个非加载 sections 改变。完整 ELF、SHF_ALLOC 布局、section 字节分别记录；不把 section 相等当完整 artifact/profile 相等，也不据差异直接判业务回归。 |
| BR07 | C4 task1.2 判定器 | 原 `test-formal-c4-verdict.py -v` 15/15 通过，覆盖重复、拒绝、错代、未提交末根、旧 snapshot 和提交后死亡等。它验证判定规则，不证明 guest Ready 或 CryptoReady。 |
| BR08 | C4 task1.1/1.3 观察前置 | 原 observer-types builder 的 debug 与 normal 构建 RC0，保存完整 flags、日志、DWARF/layout。二者仍嵌入旧 checked profile，是独立观察辅助工件；未与本轮 delivered kernel 对账，因为原正式链尚未生成该 kernel。不启动 debug ELF，不拿它跨过 profile 门。 |
| BR09 | D125 key/固件前置 | 找到用户已授权的仓库外测试 PKCS#8 路径，0600/目录0700；本轮只传路径，未读/归档私钥。`build-fw.sh` 幂等校验既有 RustSBI 固件 RC0，249856 bytes/SHA `e176b0bb…`。因为签名 producer 未到达，不能声称本轮完成 key/roster 密码学匹配。 |
| BR10 | C4 task2.1/2.6；umbrella 5.7 | 新签名 raw、原 root semantics 回读、新盘与同盘重启 consumer、RecoverOpen/Head/record 对照全部未执行。历史 C4 结果保留原输入身份，不合并为本轮成功。 |
| BR11 | C4 task2.2/2.3；umbrella 5.8 | 本轮归档实际 profile 失败轮、完整输入/日志与候选，不重复或代签死亡、坏签名、持久损坏、Block reply-loss 故障矩阵。后续修复若引出独立缺陷另行立项。 |
| BR12 | C4 task2.4 与 C5/M1 边界 | 一项跨修复工件同步缺口单独立项，既有 Entropy/MM 等修复维持各自证据层级；旧 C4 窗口完成不改作当前 freshness 证明。没有登录、用户激活、shell、普通 Assembly 或 actual deps 运行证据。 |

## 定位与最小修复范围

本轮 baseline `b4a43c0dce266157a5d133c36be88ce6248eaae7`；历史 comparator 的构建提交为 `d2c590e861d78e4c147c3f89b8f4504f3a5043f8`。两者之间产品输入包含已合入的 Entropy quality 拒绝和 MM candidate overflow 修复等；checked profile 仍与历史版本相同。没有做逐提交隔离构建，因此不把所有五根字节变化都归因于某一个补丁。

| 角色 | 变化字段 |
|---|---|
| 6 RawStore | plan、context、package revision：3 |
| 7 Entropy | plan、context、image bytes、package revision：4 |
| 9 Identity | plan、context、package revision：3 |
| 10 Credential | plan、context、package revision：3 |
| 11 assembler | plan、context、image bytes、package revision：4 |

D125 已要求在编译 formal target 前拒绝 artifact/profile 漂移；本次拒绝是正确行为。修复限于沿原 producer 审阅、同步整份生成投影，再完成同一机器代的正式构建、签名、原回读和实际启动/重启。没有理由新增 profile 构造入口、忽略符号差异或修改权限/预算。新项目的 5 项 task 全部保持 `[ ]`，本轮候选没有安装到产品文件。

## 证据与资源

[证据目录](https://github.com/Script-OS/ScriptOS/tree/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/current-boot-revalidation-20261004)包含 631 份输入原文与 SHA、原命令/日志/RC、双次候选和完整 diff、Luna 独立比较、历史 comparator 元数据、13 组 host census，以及 29 个保留工件。正式前缀 496 份实际 depfiles 列出 308 条本地路径，全部属于冻结输入；observer builder 自行清理其 depfiles，不能据此宣称其完整 dep closure，也不宣称 compiler/registry/sysroot 的完整冻结。

保留工件包括十一根、contract probe、13 个 host test binary、原 profile 生成器 binary、两份 observer kernel 与既有固件。它们是本轮构建/观察辅助证据，**不构成已签名启动链**。归档逐项解读、核对长度和 SHA 后，清理本轮 Cargo 文件 1793003996 bytes；未删除其他 agent 缓存。固件仅校验既有文件并保留。本轮未读私钥、未签名、未改实现。

新提案与 umbrella 的 OpenSpec strict 结果、源码无漂移检查及证据 SHA 清单随本轮发布。最初提案 validation 因漏 `.openspec.yaml` 中的 `skip_specs: true` 返回 RC1，补齐元数据后通过；这是提案格式修正，不是产品测试失败。
