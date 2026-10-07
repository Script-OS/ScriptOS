# B1 ordinary terminal prospective-loss copy

父提交：`58421b942df05508dbcc9a06553dca54981bf930`。本片仅关闭 `2.5-terminal-prospective-loss-copy`；原 `2.5.3/2.5.4/2.5.5`、资源总项、完整 formal ABI 与两侧 guest/M1 继续开放。

## 修改与身份合同

旧 SYSTEM/NORMAL actual kernel 的 `finish_formal_ordinary_terminal_after_d90` 含240B `memcpy`。scheduler candidate 与最终 AddressSpace gate 只读观察同一个 scratch D90 root，却按值传递完整 `BootRootStartPlan`，生成 outer aggregate copy。

在原 `PreparedBootRootTermination`、`PreparedBootRootD90` 上借用其保留的完整 root；原 ledger、scheduler bridge 和最后 AddressSpace gate 接受 `Option<&BootRootStartPlan>` / `&BootRootStartPlan`。canonical root 仍按完整值 Eq 比较，包含 generation、root、StartFact、transition 与布局/handles 身份；不改成指针或局部索引相等。拥有 root 的现有消费者仍使用原取值入口。

借用只在原 prepare→arm 前的只读观察窗口内使用，没有新增 owner、复制身份存储或跨 commit 的引用。None/Some、Active/Unhealthy、PM termination barrier、seed/Foundation failure closure、exact successor/idle、current/trap/handles 与原不可失败 continuation tail 保持。Unhealthy 原阶段语义保持，不能将 readiness mask 直接解释为所有 root 均不可执行。

## 原控制与实际构建

原 ledger seed-idle fixture 使用借用的 source/Foundation，保留独立 survivor 和依赖阻塞；新增 transition 漂移及 foreign generation 的 `StalePermit`/零状态变化控制。原 Life＋FormalPublication＋ledger 联合 fixture 在实际 prepared D90 上核完整 root 值，并让 future-wake candidate filter 借用该 prepared root；原终态 source stale 拒绝保持。

固定 nightly-2026-07-20、offline/locked、jobs2、incremental0，串行运行原 sos-kernel lib suites：default1089 passed/0 failed/4 ignored，formal-m1 1234/0/4。host request626、receipt post-source626、candidate626 与实际 producer626 完全一致。原 warning 日志保留，不扩大本片为 warning 清理。

未修改的原 `build-m1-machine.py` 新执行20 calls，均 RC0（137.341s）；实际 SYSTEM9/NORMAL4 roots、两 kernel、原完整 Manifest/source/signed image 与 HiveBase ELF 保留。source6758592B，SHA256 `5d03eb73bc9ca45087e5c4bf7e638775dffb2a548d7d589024db732388bad8cb`。producer 明确 `runtime_admission=false`，构建成功不代表运行准入。

## 原 actual ELF 门禁红绿

原 `verify-formal-abi.sh` SHA256 `7e4ae55359c19c14905475fd656cdb681dd6e29f4712130afcd26b104f48ee52`；提取的原 verbatim 检查块、copy guard、16KiB frame bound 和 fail-fast loop 均不变。旧 E25 两 ELF 原 copy/frame 门 RC1，均在第一个 ordinary outer 因 aggregate-copy helper 失败；另行原 terminal assembly 门均 RC0，不能说旧 copy 门已检查其余两函数。

新 SYSTEM ELF2523312B，SHA256 `098d0f84a37fb0f0b4e438ab8807844f22ce8aa28cf90083f8281208cb8f021c`；NORMAL2506872B，SHA256 `35d14f260ae9696bb5085d4b7bace00aa1a89cbdf73b27ca7acd4c2f1da20333`。两侧原三函数 copy/frame 与 terminal continuation/assembly boundary 共4次新执行均 RC0，source/helper/tool/ELF before-after 全等。

| 三 terminal 函数 frame | 旧两侧 | 新两侧 | 原上限 |
| --- | ---: | ---: | ---: |
| ordinary outer | 576B | 416B | 16384B |
| terminal continuation Rust | 32B | 32B | 16384B |
| terminal commit in place | 320B | 320B | 16384B |

两个新 Kernel 原50-root S1、64KiB bootstrap（64272B）、D126 prefix、storage anchors 和 D90 stable-record 均通过；独立 extractor 只重绑定三个路径。此为有限静态门，未执行整个 formal ABI 或 guest。

13个 Native deployment ELF 与 E25 的完整 bytes/SHA256/mode 全等，且新实际 producer receipt 的 artifact 身份逐项匹配。原13部署/10 distinct ELF+limit 栈证明精确复用，完整 proof/log/graph 保留；不同 NORMAL Assembler 哈希仍分别核对，不能按名称合并。HS ELF 哈希变化，重新执行原 HS graph＋assembly 门：123552/131072B，RC0；未复用旧 HS 结果或提高上限。

## 失败保全与交付

E为 `/tmp/scriptos-b1-m1-terminal-prospective-loss-evidence-20261008`，保留 baseline/candidate626、旧两 actual ELF、原红绿 harness 和历史 setup 错误、新原始工件/日志、独立源码与 actual 读回、selected 真正编译 witnesses。

一次准备 wrapper 的嵌套引号 SyntaxError 发生在写文件和 Cargo 前，记录原错误并修复 wrapper；产品未改变。target-retention-v1 包名 prefix 错误，仅保留 dependency files；v2 保全 v1 并补充实际 `sos-kernel` 两 host executables 与 Native rlib/rmeta。原始 inventory 保持，清理使用 v2 完整 witness 清单。外部私钥字节不进入包。

候选冻结、独立 review、实际 tar 成员 bytes/SHA256/mode 读回及本轮两个 owned Cargo target 清理记入固定交付补充。同目录证据包为 `20261008-b1-terminal-prospective-loss-copy.tar.xz`；清理晚于真实成员核验。他人 WIP、targets 和旧固定证据保留。

### 固定交付补充

候选F为1078525B，SHA256 `5645db3af9eda06ba3f4ceb024cd676ec1b83527735d961c1709a2f4cb8fb981`；2174文件/454033948逻辑B/278目录mode、owned6/source626/foreign9/index固定。独立候选59/0，仅本复制回归PASS/STOP；原2.5.3/4/5、资源、whole ABI及guest/M1不关闭。

STOP后只加入review leaf及其descriptor绑定的外部readbacks、F和归档helper。archive为44662876B，SHA256 `c31cd09d5fcbd22a03c25f5fde71d8e30d3122df589110d38b719aa990546d47`；2208 payload/456156083逻辑B加manifest，共2209实际成员，hardlinks0。逐member stream读取bytes/SHA256/mode全等，原2174文件保持。manifest460149B，SHA256 `73bd6ccfa86e966a7d359e6da1302982331b1902935c5caf2e4d94d32eb3cde6`。包内MD仍是原候选，本段为包外交付补充；目录mode由F保全，不以没有目录成员的tar宣称解包目录mode已验收。

真实成员核验后，逐项核两个owned target原inventory与v2 selected witnesses，再清理host588和Native2470文件，共3058文件/2064864847逻辑B；两目录均不存在。他人WIP/target及旧固定证据保持。外部receipt为 `/tmp/scriptos-b1-m1-terminal-prospective-loss-final-archive-20261008.json`；exact7路径单独commit/push和独立remote读回由包外receipt绑定，避免文档自引用。
