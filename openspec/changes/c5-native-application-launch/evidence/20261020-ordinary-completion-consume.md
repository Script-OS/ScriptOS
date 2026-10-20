# Ordinary Completion 持久消费与原 PM 行复用

2026-10-20。正常首 ordinary 持久消费子片已完成分层验收。基底 `44f1e2e62648a36dd202dcfed93b287a5c5e22ca`；沿原 task174 `ORDINARY-DYNAMIC-COMPLETION-ACK-01`，不新增任务编号或 checkbox。

## 实现出口

PM service 从 revision2 硬切为3，原 Start 两 Move/完整 CoreInitialPlan、KernelABIRevision25 不变。Fetch 在原 direct Assembler 身份下逐块交付同一 sequence/outcome 的480/480/320B，Assembler 核原完整1280B CompletionRecord及全文 digest。PM 保留原32行 RAM journal、先接受再 Kernel exact ACK；Kernel ACK不代表已经持久消费。

Assembler 在 Namespace clean idle 用原 domain4 RawStore owner window，同步保留一份事务栈：读原 Head/retention、生成1392B CompletionHistory、原 ObjectPut/claim、独立 per-object retention Ref、原预期 pair 的 Head CAS。对象哈希使用原 RawStore 域；BootGeneration/RAM sequence 不当跨boot唯一键。Head durable success 后才 Confirm；PM只对该行原本地 Coord typed Close，known success后清 marker/发布有界 last-consume receipt，再 Reply。旧确认不能关闭复用行的新 target。

未知或非canonical的 Snapshot/Start/Wait/TakeResult delivery/envelope/operation-specific reply/Close 在精确 trap 处保留原栈；不先 Close/Abort 或继续写，不靠新 invocation/op id/Head 基线前进。标准库 Infallible 加泛型函数项保持静态调用图，不扩大 owner、预算、容量或 Kernel 操作集；canonical Wait timeout/epoch mismatch仍走原Cancel/grace；即使grace Wait规范成功，仍保同一终态Invocation与intent并hold，不Take/Close或推进后继写。hold没有完成时间或跨boot恢复保证。

## Host 与 Guest 的分层验收

- Host33使用同一 World、同一 cache<32>和同一 PM client，真实 Published/child主动 NamespaceClose/D90、完整读取与 exact ACK、原 Coord typed Close、row0复用，journal序号1至33。原 Kernel Audit capsule被原消费者取出保存在Host Vec（66条且严格递增），原creator zero-right Process观察句柄和LA按显式工作负载关闭。不是满32行压力、Native Audit持久化、自动应用重启或故障源清理证据。
- Host typed Decode guard注入7个故障位置，检查最后执行的exact call及无后继效果；Raw脚本核三块全文→ObjectPut/retention/Head→Confirm，unknown Raw TakeResult保原调用。PM cache另核迟到确认、HistoryReplaced关闭旧Coord不触新代及未知Close不清行。
- Guest沿原SYSTEM9/Namespace首ordinary前缀；新scope仅观察成功uaccess后的公开ABI字节和NativeTrapFrame，不读业务argv/env/provision、私有Rust布局或Raw owner window UVA。固定当前machine store、独立BLAKE3、完整原Completion及PM Received认证身份，在同一实际捕获流核原持久Head→Confirm→原typed Coord Close→next Empty Fetch→同PM实际Restore的必要因果关系。provider Receive/Reply的restore可以早于或晚于caller的restore/Take；恢复事件顺序不充当业务effect的串行顺序。首child的一次真实消费与Host33容量复用分开陈述。

## 原工具与证据

根目录：`target/evidence/m1-20261020/ordinary-completion-consume-v1/`。外部产物前缀：`/Users/lordcasser/workspace/scriptos-artifacts/m1-completion-44f1e2e6-20261020-`。

| 门 | 最终记录 |
|---|---|
| 原4个fixture producer/原17对/原83path corpus | fixture-production-v1/receipt.json；SDK122只3路径相对基底变化，等于当前P4原record，非旧v7 |
| 原catalog helper/4个derived bindings | catalog-production-v1/receipt.json、machine-bindings-v1/receipt.json |
| 原Native20calls/Native13 | native-production-v4/receipt.json，232.003s；Native静态证明不是Guest |
| 双Kernel原54runtime+1bootstrap+1restore/16ELF | resource-gates-v1/receipt.json；预算保持 |
| 原6 whole-lib Host/旧roster属性与次数 | host-full-v1/receipt.json；3957P/0F/10原I/0filtered，Source1636P5I；全部旧名单/属性/次数保持，新增18 methods |
| Python原预算与事件边界负控 | python-gates-v5/receipt.json；sort12、Guest verifier71 |
| 原300s Guest strict新scope | v5 实际 PASS；283.607s，GDB0、非timeout、全部输入稳定 |

Native明确使用nightly-2026-07-20（rustc1.99.0-nightly）；完整Host明确使用rustup stable rustc1.98.1。早期 ad hoc 诊断实际Homebrew1.99.1，不能因RUSTUP_TOOLCHAIN变量称stable。Source719=原717+wrapper2，Root3受限fixture仅stat；原compiled producer内部读/验/哈希，agent未读keys/opaque Source/raw/private handoff。原20-call source projection与fixture SDK分别对齐，不借来源不同的旧ELF代签当前输入。

ELF相对前一Native18：System Assembler file +47432B、text +37810B、BSS +4096B；PM file +10488B、text +6640B；System/Normal Kernel file +7000/+6960B、text各+3996B、rodata各+618B，data/BSS保持。完整16项见resource-gates-v1/elf-cost-summary-v1.json；这些是artifact尺寸，不是runtime峰值。

## 保留的失败与收口范围

Native1原independent pre-ELF selection拒绝；由原catalog helper产生当前4个binding后Native2构建到HiveBase，但原sort源码pin门拒绝。Root实际重审7个旧source pin与新增consumer closure，不改原sort类型/count/descent/栈限。Native3仍FAIL：原system-assembler checker拒绝close_buffer的runtime fn pointer（unresolved-indirect@6ce1c）。泛型函数项修复后，只有全新Native4的原20+13实际PASS。失败receipt/ELF/公开callgraph均保留。

SourceCaller早期2case诊断1P1F的BufferClose错误是test helper错用IPC路由，修为原objects路由后2P；Kernel产品BufferClose不改。33轮早期StartFailed Namespace stale断言是错误预期（落盘v3–v5与更早console诊断分开，后者没有disk receipt）：原abort按合同把staged Move恢复到原PM source raw/generation，Binding.owner不是当前handle table owner；没有据此修SUT。后续正常Published工作负载v6发现creator观察句柄没关闭、v7发现未消费Audit capsule、v8编译限定名遗漏，分别补原显式消费者/关闭/限定名，v9实际PASS。最终精确66条/顺序加强仅由最终whole Host结果签署。

Guest v1实际在9Ready/post_nine后FAIL：原PM Start Receive296B走candidate分支未填通用covered，却先被通用coverage拒绝（GDB1、非timeout、292.495s）。原失败Receipt/trace保留。新增entry ordinary BP还重复原第九Ready末尾已有arming；删除冗余断点只恢复原观察范围，不据此断言性能因果。

Guest v2实际timeout300.197s，原FAIL不改：41 Namespace calls、完整child exit/PMACK/postACK，客户端359 calls/112 waits含三块Fetch、Raw8calls、Confirm及后继多次Empty，但未采到PM服务端事件或最终Restore。独立按公开Rust oracle核出观察器把Start deadline/epoch的2/3误当inline的4/5；同时真实Receive是revision先清零4B、body offset4的L-4B、joint commit后发布revision3的4B，旧单copy假设也必漏。合成trace曾镜像错误ABI；修正后按独立公开SDK/Kernel构造器与三段copy正反控验证，并补known Close exact success负控。此前Empty轮询不签服务端typed Close或严格Guest PASS。

Guest observer曾误吞Namespace provider、漏Raw Start/Wait/Take/Close/descriptor Close，已增加实际AST helper harness；全局因果判定曾混用calls子集与events全表索引，负控保旧误接受/新拒绝。纯测试不能替Guest执行。本次失败wrapper（PM bin额外Host编译、零过滤/错误filter、KeyError等）不算实际门通过；原日志分别保留。

三个结束的失败Native Cargo缓存清理前保留982个.d/可执行文件142383365B、原ELF/日志/receipts，移除4320908377B逻辑缓存内容；当前Native4和Host保持。见ended-native123-cache-cleanup-v1/receipt.json。

只关闭本次正常首ordinary持久消费/原PM typed Close/行复用的有限子片。父task174真实profile日志满/完整Unhealthy尾、生产provider/sticky/owner-client/bulk/activeDevice/HS联合执行、第7/8/F2/DYNAMIC及完整M1保持开放；没有自动respawn或跨boot exactly-once声明。

Guest v3实际non-timeout FAIL（262.934s，GDB1、输入稳定）：PM operation2的208B三段Receive已采到，随后同一PM Snapshot先经过PM capability入口，再按原Rust fallback进入MM basic；观察器同时给两入口装同callback，第二次误报overlap。failure PC offset1441302精等该产物mm_capability，RA1427010在PM入口1426030内。原记录保留；需按实际原入口与内部fallback分开观察，不能去重真实独立调用或将此FAIL当闭环。

Guest v4实际GDB0并到达consume complete/finish，但原整体FAIL（281.841s、输入稳定）：纯reducer将无attachments的CAS/Begin descriptor错误要求attachments_offset=136/64；正式RawStore编码器与实际公开三份descriptor均要求0。改正两predicate与合成fixture并加非零offset负控后，原公开trace诊断暴露13 Fetch Start/12 PM Fetch Receive；observer等caller Start restore才登记请求，provider可能此前已Receive，重复[0,0] pair又不足以关联。需在真实Start entry登记op/pair/原deadline并精确关联PM三段Receive；原GDB marker不代签整体PASS。

## 最终实际 Guest 与输入关系

原工具 v5 严格 PASS，wrapper 283.607s；GDB0、非timeout、输入稳定。实际9 Ready/9 Reply，Namespace public calls 41、Wait 2；Completion public calls 126（PM 38、Assembler 88）、Wait 22，最后同PM consume complete/原两个finish marker各1。必须同时通过原Namespace前缀与新scope reducer；GDB marker单独不签PASS。

observer-v5严格使用公开ABI oracle：无attachment的Begin/CAS descriptor attachments_offset为0；有Borrow的Write仍48。PM请求在Start原入口登记op/inline pair/原deadline E，provider Receive允许早于caller Start restore并逐项精确匹配；PM Reply effect可以先唤醒client，恢复记录不代表业务effect串行顺序。原known success Reply、全body/digest、原1280/480边界、CAS/Confirm/typedClose/client custody与最终samePMRestore均保持。新增内部client引用在emit前pop，事件保持exact9key；三段Receive为zero4→body→joint commit后revision3。

Native4的719输入逐项保持。完整Host执行后只有两个不在其Rust `.d`中的observer Python文件变化，集成v2/v3/v4/v5各自保留；最终文档在实际执行后另行有限CAS。原Host Rust/fixture和Native输入未重命名、借用旧产物或以纯诊断代签新Guest。原69/70 AST方法关系与当前71项实跑见python-gates-v3/v4/v5；更早点号汇总不单独声称逐名roster。

### 原收据固定值

| 记录 | bytes | SHA-256 |
|---|---:|---|
| fixture-production-v1/receipt.json | 2130 | `c8506492330056d9d09a789316ed1751303398c81044220a2467f91d761d1d9f` |
| catalog-production-v1/receipt.json | 1561 | `f8edbeeea3fdb53095fe655b20c96aaf435461d171e5efaedc1d449e8eecf0f0` |
| native-production-v4/receipt.json | 1446 | `3b681c71a30257cc99270fe94e47741e92a1d369fb2a0e5f0f17187f30daaba5` |
| resource-gates-v1/receipt.json | 167122 | `c125cd897b201941d002a238291d9432bbabe2bb55285e9a0bca3599d792a513` |
| host-full-v1/receipt.json | 1396495 | `15a23c290a6de668214ec2a16cc22605960745e2d179f57c72db19a2ed526e61` |
| observer-integration-v5/receipt.json | 1322 | `4e8708cbebf21355085ec54d0119b44e8442998df085600e9c35a6194aba93e4` |
| python-gates-v5/receipt.json | 1199 | `43c7cfd050fd01d38895881e2c984a0f2f85f501fb45af900ed6cacd6793277c` |
| guest-mainline-v5/receipt.json | 1280 | `675807216d97313df7fa670f78c6c465ff25d14738367bd519d518ca437795a5` |
| /Users/lordcasser/workspace/scriptos-artifacts/m1-completion-44f1e2e6-20261020-guest-v5/receipt.json | 126311 | `cc1f7d7d6050033c96e35ca09d2b23df50f8e65386110ff94b4a039ddd158bf5` |

最终源码/fixture原83path集合、Root3仅stat、Git基底/index/status、全部门与失败收据、预算/成本和post-execution文档关系统一固定于 `target/evidence/m1-20261020/ordinary-completion-consume-v1/final-candidate-v1/index.json`。该冻结待独立review签收后才commit/push，不以本记录自动关闭父项。
