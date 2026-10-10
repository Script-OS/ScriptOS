# B1 M1 已完成根的后续 D90 消费前置

## 固定输入与范围

本项 `2.5.2` 的 parent 为 `d3fe7f2a781d46fbc512cee8c111d7e29625b7d4`。仅修改原 ledger 与 production runtime 两文件，复用原根记录、typed CompletionRecord/closure、owner ack 和 D90 回收入口。完成掩码即时推导，不增加持久字段、cursor 或回收 owner。

原整代迭代仍返回已完成的 published root 或 RolledBack journal；final wave 仍为这些根准备释放，完成观察也要求部分完成集合返回 WrongState。这是后续 seed 局部完成的消费前置。Life 的旧 Process tombstone 在首次 slot 占用后仍可读，至同槽下一份 kernel-minted completion 才被替换；AddressSpace 旧引用在复用后失效。不能把第一次 Process 复用描述为旧 termination 立即失效。

新 `completed_root_mask` 逐槽核原 root Process 与完整 termination，随后使用既有 published/unpublished typed completion、closure、retained identity 和 ack validator。缺记录但 ack 为真、跨槽复制、closure 漂移及 known roots 之外的记录均拒绝；完整记录尚未 ack 返回 WrongState。跨槽关联不可省略：published validator 会按记录的 Process 查回实际原根，不能仅用其成功结果认证遍历中的另一槽。

原两个整代迭代在原 PM/D90 屏障之后跳过已完成根。原 native completion observer 由同一 exact mask 对账已知全集；final wave 为剩余根保留原 Life、IPC/Device/Wait/resident/closure 预检、共享对象总引用检查、PM 首先关闭观察、Life completion→ledger record→Life ack→ledger ack 顺序和最后的 MM/registry retirement。完成 MM 的旧 Life termination lookup 使用同一保留记录观察，MemoryControl 原 preflight/commit 不变。

本片保留整代无执行/无 Wait registration 与 PM/MM 准入门，不交付 seed 局部回收入口，也不改变 health/Ready、PM 回复 ABI、StartPermit Wait/Close、分类或 source owner。完整 `2.5`、`2.2/2.3`、NORMAL4 实际 producer、资源 freeze、protected transport 和双 VM guest 继续开放。

## 真实 host 链路与边界

扩展原 `pm_termination_after_mm_start_failed_still_sees_exact_pm_and_cleans_pending_child`：使用三根真实 Life/Fault/resident/WaitCore、PM 两个 permit observations、MM StartFailed 和 child rollback。原模型省略 materializer inventory，retained PM handoff 为既有 ledger fixture；HS scrub 回执来自真实 detach journal 请求的 host model，不证明原生内存清零或 guest。

PM published final close 两个 observations，child unpublished final release 后由原 Life/ledger 各自 ack。先验证 child 完成、PM 尚未入账，迭代只保留原 pending PM，全集仍未完成；缺记录/未 ack/closure/tail 负例拒绝。第一份新 draft 实际复用 child Process 和 PM AddressSpace；PM 原 typed completion 入账并双 ack 后，第二份新 draft 实际复用 PM Process 和 child AddressSpace。两份 draft 的原 detach→Fault rollback→StartFailed→scrub→typed final release 产生下一份真实 completion，分别替换旧 child/PM tombstone。旧 Life termination/completion 此时确实失效，原 ledger 的两份 completion 与 ack 仍可校验；MM 仍未完成，不能把部分 mask 当全集或退款许可。

有效、已 ack 的 PM published completion 分别复制到 MM 和 child 槽，均要求 StalePermit。原 Root identity、完整 termination、typed closure 和 ack 共同决定完成状态，不依赖旧 live slot。

两次初始 fixture 错误分开保全：第一次错误期待首次 Process 占用就失去旧 tombstone；第二次同时创建第三份 draft 耗尽原四个 authority 槽。最终只使用两份新 draft，没有提高容量；修正后的定向测试 RC0。红脚本最初的单行 matcher 不匹配 rustfmt 多行条件，尚未启动 Cargo 或改源即退出；这是准备错误，不计产品 red。

## 最终控制

| 控制 | 结果 | 范围 |
| --- | --- | --- |
| stable 1.98.1 formal-m1 lib 串行全 suite | 1175 passed / 0 failed / 4 ignored | host |
| stable 默认 lib 串行全 suite | 1060 passed / 0 failed / 4 ignored | 原 single host 回归 |
| nightly 2026-07-20 原 JSON RV64 formal-M1 release lib | RC0 | native library，非 kernel ELF/guest |
| scoped rustfmt、git diff-check | 均 RC0 | 两个产品文件 |
| 最终归档二进制定向执行 | 6 个 exact 1 passed / RC0 | 扩展原测试、原 D90 observation/reuse、原 tombstone ack 用例各两配置 |

原 tombstone ack 用例的 AddressSpace closure 是明确的局部 fixture；新增替换步骤则执行原完整 draft teardown 和 typed final owner。两者不能合称全 M1 native publication。

两个限定反事实使用完全相同的最终测试，均无 adapter 或编译错误。第一项只恢复 parent 的两个原 iterator 正文：0 passed / 1 failed / RC101，失败在已完成 child 仍被 rolled-back iterator 返回。第二项仅撤掉新 observer 的逐槽 Process/termination 关联：0/1/RC101，已 ack 的 PM completion 复制到 MM 槽后错误返回 Ok(7)，最终要求 StalePermit。两份归档反事实 executable 再次 exact 执行也分别 RC101；每次执行后原两个产品文件恢复冻结字节。该控制不宣称运行原 native final-wave helper 或 guest。

Luna 对固定最终两文件核完整 body：五个既有函数体改变（四个生产函数与一个 cfg(test) 测试），新增一个 observer；其余源码在去除这些完整项及附属注释、恢复新增项原空行边界后逐字一致。13 个指定原 barrier/typed closure/completion/ack body、ledger41/runtime38个 struct/enum 声明均未变。Root 回核 37 个完整函数快照、158 个 parent/final 类型快照、冻结输入及反事实范围，共1538个机械检查/0 fail/新增actual0；真实执行另见日志。这不是全仓语义审计。

独立 reviewer 固定最终源码与实际控制收据 `root-d90-final-source-and-actual-controls.json` 为165321B / SHA256 `e7c80c8282ae5c36ea10dc5f73bbfedbbea7089d835b41793de9ce710dbf7d3e`，1301来源/关联检查0fail，新增actual8（6green+2expected red），无Cargo。追加源码审核收据4562B / `6a7c5f160b638994b38d625a85771a432ad5caa5075a9a019e6ec93e25849822`，12检查0fail；产品和限定host控制认可，固定发布/OpenSpec与归档由后续对账确认。历史WIP locator/fixture失败保留，不能算最终产品red。

## 固定编译输入与磁盘

最终 ledger568875B / SHA256 `b9bf63138df877487fc707c0110a31b76110d58eb830f6547a16f52cc86c8bef`；runtime917902B / `16ae204ac577492492905570ab58596c9bdc968289bd68329a6ad9b1c6835747`。控制前后656个仓库代码输入冻结，foreign code精确 parent。最终及两项反事实各72 raw depfiles、1036个 target-state 输入（177 repo +859外部hash）、missing0；并集包含先后host/native工具链状态，不声称每个文件由最后单个控制消费，外部仅保留hash。实际argv/env、日志、源码、depfiles、两个最终host executables、两个反事实executable和原RV64库均保全。

最终M1 executable49923080B / `2c392c99e6a2697320e62adfb9d8c8fdfb81b940f7e4242d1f661332a2d17f52`；默认41187976B / `8a52fa15cc822f2c46c7a9a9ef9635543a9ddfa1e378d2bb080f324b2fad8dc6`；RV64库23013126B / `a0660cc259e6dc3dd3c2a66a98ca8ce477ea49f1939a8289e7bcc93f8b5fca26`。

保全后仅删除本片 `/tmp/scriptos-b1-m1-completed-root-reclaim-target-20261007`：723文件、751089199 logical bytes、770359296 allocated bytes（约735MiB）。保留reviewer/foreign targets；APFS snapshot/shared allocation不保证等量物理回收，清理时盘余42GiB。

归档 [20261007-b1-m1-completed-root-reclaim.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-completed-root-reclaim.tar.xz)：40949580B，SHA256 `e3a19c2c6475f75cc87829c998d0ba577119aaa19e21644bebace6415f84190f`；1115 regular members / 1114 payload files / 287271179 payload bytes，成员字节与 manifest 全部逐项回读一致。两项 strict OpenSpec 与 owned diff-check RC0。
