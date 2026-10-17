# 既有 Native21 的普通 PM target custody

`ORDINARY-PM-TARGET-CUSTODY-01`，基底 `32f53f37494c2407dbfacf55541a5d6787d69baa`。
前两片已经提供实际 PM-current 授权与内部 Discover Core/Runtime；本片先让原 PM
consumer 接已有 `AcquireTargetProcess`。唯一产品源是
`crates/system-services/src/bin/process-manager.rs`；Native21、Kernel、Shared、SDK、
profile、容量和三篇冻结权威文档保持原 pin。没有新的 operation 或持久 owner 表。

## 原不变量与实现

原 single Pending 仍独占已 Receive 的 Permit/Reply。Wait 观察到 CommitEligible 或
Terminal 后，先走新 Acquire 阶段；只有原 SDK 规范解码成功、exact Process raw/epoch
已保存在 Receive 循环外的 cache，才允许 Commit。cache 为32个
`Option<StartTargetProcessResult>`，上界来自当前 PM 的32槽 HandleTable，不扩大任何表。
它只存原 capability 观察，不复制 ProcessId、owner、生命周期、journal 或 cleanup 状态。
Permit Close、Reply 完成和下一请求均不清 cache；本片尚无 target Close/槽回收 consumer。

- unknown Acquire 保原 exact TrapCall、phase、Permit/Reply。下一轮先重试该 call，
  不重新 Wait、Clock 或 Receive；仅原 Yield 可在 unresolved 期间执行。
- canonical DeadlineExceeded、ClockEpochMismatch、HandleTableFull 只说明本次 attempt
  无效果，允许清 call、刷新 deadline 重试同 Permit；不刷新 LA ceiling、原 witness 或 target。
  它们不能证明更早的 unknown 无效果。满 local cache 时 fresh 非 Terminal Acquire 在
  Clock/调用前背压，保已收 pair；Receive 因原 HandleTable 满的规范拒绝也按背压处理。
- exact raw+epoch 去重，同 raw 不同 epoch 拒绝为 noncanonical；成功后意外无空位也保
  exact call unresolved，不覆盖 cache。满 cache 的 Terminal 仍可取回原 cached witness。
- 只有此前 Wait 已观察 Terminal，canonical OperationDenied 或 ProcessExiting 才允许
  进入 `Commit { target_retained: false }` 解析原 typed failure。其他拒绝、Stale、
  noncanonical success 都不能提供这一凭据。未持 target 却得到 typed Started 时，保
  exact Commit，不 Close、不回复 Started、不取下一请求；typed TargetFailed 才能正常收尾。

原 typed winner、deadline/Cancel、CloseExpiredReply 与 unknown Close/Reply 的 custody
继续沿原状态机。这里没有把 target 保留等同于死亡通知交付；从未 Acquire 的 terminal
target 和未交付 PM 的取消 target 仍待后续 Discover。

## 执行回归及夹具范围

四个新 common test 在下表五种配置均实际执行：跨两请求/Permit Close/Reply 后保 target；
unknown Acquire exact 重试并去重；known-noeffect 与32项本地容量背压；Terminal missing
target 只走 typed failure、无 custody 的 Started 保 unresolved。满32项用 SDK 观察数据验证
local bound，不宣称真实 PM 同时持32个 Coord 加其他 handles 在原表中可达。

原30个唯一 test name/属性全部保留，13个旧 body 因新参数、Acquire 前置或 trace 发生修改，
不声称旧 AST 逐字相等。两处旧 Terminal→Started 正向先保存原 SDK 观察，再模拟 Kernel
cached Acquire 回复；这是协议 mock，不是 fresh Kernel grant/current 证明。M1 原
`expired_reply_is_closed_before_pm_receives_the_next_request` 仍以编码合法 Receive 请求
执行实际 server loop，验证 CloseExpiredReply 后才能下一 Receive，只插入必要 Acquire/
phase Yield/Clock trace。Kernel 真实 current/原 witness 的 authority 仍由此前 Foundation
测试及本轮完整 SourceCaller 独立执行，不由这些 mock 代签。

| 完整 PM Host 配置 | PASS | elapsed | actual ELF bytes / SHA256 |
| --- | ---: | ---: | --- |
| default | 22 | 1.468s | 2111632 / `66bcb01d2359becd330e28a8b7063665efe5a66120add84d4cec516c9fd859a1` |
| c4-memory-import | 22 | 0.812s | 2111648 / `bc07ed9876075027ded13ed3fafb07f6ee69b59678727e3b45b45eae45ad22d3` |
| c4-memory-import,package-verification | 22 | 0.716s | 2130352 / `de46d54b55fd1b5fc181a3af5127547fdd6102d199a6fb0497b5b43350ddca20` |
| c4-memory-import,m1-boot | 15 | 0.654s | 1622800 / `8a64b8fd402011fba31669ea41e55a6a4fc247adfd3caf71e8e81bd962e36bba` |
| m1-boot | 15 | 0.910s | 1622800 / `6b221bfc6fd51460a80b3592398a8c5b44231d0c6cc8affba025a2957d3f80f7` |

各组 RC0、0ignored/0filtered、Cargo fresh=false，源码前后稳定；固定原 Host
32MiB thread stack、2 test threads、incremental=0、jobs=2，不缩名单。独立 Luna 的
`final-pm-rosters-v3-luna.json` 为33733B /
`1035ec80b72fc7968794a3a03f4f4e6f8164515d54cf4e3fcf90ff3c09239583`，核实际五份 ELF、
十份日志、request/receipt 以及完整执行 Counter。旧实际 baseline 仅 default18、C4-only18、
M1+C4 11；不把本片首次跑的两个 official 配置伪称旧执行结果。新增四项之外保持旧名单；
两 official 当前名单分别等于 C4-only、M1+C4。Luna 另核673文本 pin、40非文本未读取；
Root 与主 reviewer 核全部713项公开输入。

## 保留的失败与修正

v1 default 在 test compile 101：新测试误把返回 u64 的 `pack_wait_observation` 调用 unwrap，
未产生 actual ELF/harness；仅修测试。nightly rustfmt 不支持 file-lines 的拒绝原样保留，
后续只应用与修改区间相交的60个格式 hunk，12个外部旧格式 hunk不动。

v2 wrapper 初次误替换 Runtime 输入目录后缀，失败在 Cargo/request/log 之前；保旧 wrapper
及 `wrapper-attempt-v2.json`，只 rmdir 空输出目录。重跑 v2 default/C4/C4-official 各22通过，
M1+C4 为14PASS/1FAIL/0ignored/0filtered：旧 expired Reply trace 预期 op2，实际新阶段是
op4。actual1622800B / `ed7040b4e9b654d9320ac876fd4e31a20e8fa93d71d4e5601a58a823621b1c07`
和原日志保留；顺序停止，未运行 v2 M1-only。v3仅修该旧测试11行 mock trace，生产部分
与 v2 字节相同；最终以五组完整 v3 为准。不存在靠过滤略过失败的验收。

v9 producer 的未执行 request draft 也保留；实际 request 已修正 purpose/源码 receipt 为
本片 v3。它没有用 draft 执行或继承上一片 v8 的完整机器结论。

## 全新机器工件与实际成本

原 `build-m1-machine.py` 使用 pinned nightly2026-07-20、generation sequence1，原20调用
全执行、完整13根 Native Stack/SP 通过，247.656s、RC0。原工具生成新 completed 并核
source inputs unchanged。没有改原预算、checker、递归门或夹具；既有外部测试私钥仍仅由
原 producer 消费，agent 不读取/hash opaque Source、raw disk 或 private key/handoff。

本片目录为 `target/evidence/m1-20261018/ordinary-pm-target-custody-v1/`；全新 producer
回执在 `target/evidence/m1-20261018/current-m1-native21-pm-custody-producer-v9/`，output 为
`/Users/lordcasser/workspace/scriptos-artifacts/m1-native21-pm-custody-32f53f37-20261018-v9`。
原 producer map711与 audit713的差集恰是两份 sort-verifier `.py`；两份 ignored fixture
pycache 均包含在两 map，不得把此差集误写成 pycache。相对基底713源只有 PM 一个变化。

两角色的实际新 PM ELF 均64192B /
`f0a0094af2ce505ab25e53fd4f0c959847254bb98cf80e0aa49c025bbcb68040`；原 producer 中
SYSTEM PM 实际编译14.193s、fresh=false；NORMAL PM 构建记录 fresh=true，不能统称
两次实际重编。17份 artifact 中 NORMAL PM/MM 为 fresh=true，其余15份为 false。三处
SYSTEM Cargo basename（audit/assembler/kernel）随后被 NORMAL build 覆盖，其 SYSTEM
值由保留 inputs 副本及原 receipt/post-ELF binding 核对，不称当前 cache path 仍相等。
与保留 v8 PM ELF63536B / `63f30eb1719b05f058a04140309fe6782d087436042f6c9541d6fc2fc7e1e8a0`
及其原13根 proof 比较：`serve_ordinary_starts` frame1504→2128B（+624B），`pm_main`
624B不变，新 outline `execute_pending_phase` 为96B。两侧原完整 `_start` call-depth均
11728→11728B，原 SP 有效限额65264B、stack65536B、initialSP65520、padding256均保持。
局部增长真实存在；较长其他路径仍主导全入口深度。没有测 Option/cache 布局，不能从
frame 差或两个 u64 推断512B，也不声称 dynamic peak/新 caller 零成本。旧 v8 Cargo cache
已不存在，比较读取的是保留 ELF/proof/receipt，不假称重新读旧 cache。

原完整资源 checker block81777B、两侧完整53项逐名逐值与此前 Core 门相等：bootstrap
SYSTEM65456B/NORMAL65296B、runtime max248400B、restore0；实际新 Kernel `.bss` 两侧
30904320B。current SYSTEM Kernel3183352B /
`ec931b5a7388e3fdd057cd4f3ecf68cf1c2bb40332e373cf5977d09526d544bf`，NORMAL3167760B /
`1d73d34b63e6ae4203fc8b591554420d69979c99473cd9cd0460624c0b625cf2`。
这是本轮 linked static gate，不是 Guest/runtime peak 结果。

### 当前 SourceCaller 完整终态

显式绑定全新 v9 Manifest/Source、sequence1，原 compiled Rust parser 消费 opaque Source，
agent仅核其stat metadata。完整 `cargo test -p sos-kernel --lib --features source-caller-host`
不加filter、不缩roster，保持原5个ignored和固定Host参数。RC0、1578PASS/5原ignored/
0filtered，480.121s（harness457.40s）；实际重新编译 fresh=false，ELF71160480B /
`d8d63b6172b8a1a71742026c557e82deffab08cb54ff53f3484bdad1fc85e5a4`，不是上一片
Runtime-v5的旧binary。原713公开源、22份新producer公开输入与opaque metadata前后稳定。
全部1583条(name/result/完整ignored reason/should-panic及多重性)与已验Runtime whole-v5
相等；本片未新增Kernel case，不以四个PM协议mock增加Kernel证明范围。

这轮让原SYSTEM9 current/Acquire/Discover、真实D90/D130五页物理尾和原SourceCaller都在
新机器输入下重新执行，但Host PM server mock与Kernel内部真实链仍是分别验证；没有
通过拼接两组测试宣称实际Native PM trap-return、Guest或完整生产回收交付。

### 精确公开回执

- `before.json`：120175B / `b2965749c9bf173cdd7bf65d32f29d57274579a8c9872b214899e60b23be5521`。
- `source-candidate-v3.json`：117854B / `5efd311564ebafbf86f56425b50a2f4d4246a180e309bcd01b8a1ce13409134e`。
- `source-candidate-v3.patch`：48759B / `c3e1d00afb41d0402f505b81bdec9ce210ecbc9f55c4c74c868f6c2ec0391b18`。
- v9 `request.json`：238931B / `e9ddd90f4ac35c7db5aa383c105bfa3876d179f1f91bc7ac715858f75124a576`。
- v9 `receipt.json`：4178B / `7153b5eff353a4c3fd62f66d10a215a1db96f30faba3f9b1b5b3cd7e6ee3a65d`。
- v9 `completed.json`：118434B / `9b2fd9e1ef26bc26073d8b854f058b2b47c9ab60ce4e2dabe7b39a571d8ad245`。
- v9 原13根 receipt：199571B / `71ca5c2744ad35661d14dc9a091c245b334f7b00826a28ff57ce086e99585613`。
- `pm-linked-cost-v3/comparison-v3.json`：7166B / `daf9a6a55d98d0350d32b15701e4bdaef855fa5fe879119c2d02ef31c729ccf2`。
- `resources-v3/receipt.json`：8731B / `d0dadd6c3540dc0555471021b8b7d3b28ca30482e29515cf989ac6fe73513a86`。
- `kernel-resource-comparison-v3.json`：579B / `b0f828afe5a7a61cc70d247af280c814ffa38001040f18560ca3284c6ef08d36`。
- `kernel-sections-v3.json`：901B / `e31484a282b8fcd7f84a48ac132b14781432fcfd0f6fda1e480c96ee43cb0f22`。
- `source-caller-full-lib-v3/request.json`：242219B / `fdf07f07573c315b020891b7d69b065c2930a4f9baece21dba1e97e3149620ac`。
- `source-caller-full-lib-v3/receipt.json`：1212B / `8ed40a8eab270630fe556cf31a206c8c01ad1238ea07dff7c79db25f95f4bcf0`。

最终 `source-final-v1.json/.patch` 与 candidate-v3 逐字相同。原 before 和仅登记任务的
CAS回执分开保留；review仅在原四账本精确preimage上完成有限关闭，Root按最终index
核四份实施文件与四份review文件、两项OpenSpec strict、本地链接和diff check后单独
commit/push。保实际ELF/回执/公开绑定后再清理已结束的owned Cargo缓存，不删除证据。

## 尚未闭合的整代收口

review 对抗核查 WaitEligible→Acquire 之间的外部 Prepared abort。当前未确认 Active
生产入口：LA revoke/epoch 只使原授权在 Commit 时失效；issuer Close/epoch 不直接 abort
PM-owned Permit；D90 从原 coordinator owner 表取 owned Permit，Assembler Move 后已不持
该 raw；PM single Pending 无并行 Commit/Close，Prepared child 不执行。没有为未证实的
竞争增设 re-Wait 或新 phase。

但 Foundation loss 是原已确认的 nonActive 边界：未获 witness 的 Acquire 可返回
ProcessExiting，ordinary Permit Wait 要求 Active，原 Commit 也拒绝 nonActive 且未提交的
target。PM 仍持 ordinary Pending 时能否有界进入整代收口，尚未证明；latest no-effect
也不能抹去早前 unknown 可能已发出的 witness。这并入原开放2.1y.3完整 ordinary 生命周期/
`ORDINARY-AS-MOVE-PUBLISH-01` 及 [handoff 第6/8](../handoff-20261017.md)，不混入本片新机制。
健康代 `ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01` 不能代签，旧 cutover2.4 的历史 PM-loss
teardown 不扩成当前新增 Pending 的运行证据。

后继真实 Discover operation/SDK/caller 与 Native22、健康代单目标 bounded progress、完整
DeathJournal先收取→exact ACK、Assembler持久消费和 target typed Close/槽回收继续开放。
生产 transport/Device、完整第7/8、Guest/F1/F2及M1都不能由本片 Host/静态门代签。
