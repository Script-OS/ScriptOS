# PM D90 后的 inactive 动态 System freeze

2026-10-17，从`efc0cbd8`接续handoff第6项。实际PM D90后，inactive kernel从原Life
Live槽选择普通System child，复用原rootless D90逐项freeze，之后才允许原MM kernel D90。
本片交付有限Runtime机制；第7项动态IPC/Device回收候选、第8项完整Native20机器/资源门、
硬件/Guest与M1仍开放，不以freeze代替D130、backing ACK、lease retirement或completion。

## 入口与原事实

`pm_terminated_generation`原样提取原Root selector的PM事实校验：完整published health、
Unhealthy、无pending source release、原PM实际termination及其process/epoch/AS/context。
原Root selector改为调用此入口；没有用unavailable PM位或user admission的失败推断PM死亡。

Life的`live_process_starts`先验证整个原Live槽集合，核slot/generation/process/context和
System package绑定，再返回借用原槽的迭代器。Runtime仍须完整遍历：实际Root membership
沿原完整terminal StartFact校验，拒已记Root termination却仍Live的矛盾；非Root System
沿原ASOwned lease/Life/MC/MM lineage，其他subject或membership矛盾拒绝。遍历完成才给
首个candidate，不短路跳坏后槽，不存第二owner表。该iterator本身不授予运行或退出能力。

kernel入口要求真正inactive和PM barrier，固定Killed/Kernel/ProcessExiting，coverage=None。
它不调用已经关闭的user/current门，也不授予恢复或Root能力；原物理owner检查在Active/
Revoking MC均保留。原Life重核Fault、publication exact WaitId、WaitCore、provider Closing
及Source无覆盖拒绝，不增加第二份freeze token或wait accessor。

formal inactive循环在PM D90之后、Root completion/Root D90之前，一次只推进一个child。
原enum在局部MU槽直接prepare，future wakes也沿原into producer写最终局部槽，revalidate
后原in-place D90和future wake commit。没有current terminal tuple、用户successor、切回
VU或新全局scratch；每步复用原idle栈重置循环。原Root selector在选MM时拒仍Live的child，
completion也不再只看Root集合。已ExitPending/Reclaiming的物理owner仍由原
`ordinary_creator_retirement_ready`与`preflight_retire`阻止MM retirement，未新增owner列表。

## 实际执行与有限边界

新增2项原Life测试和1项真实FormalRuntime多场景测试，原roster/ignored均保留。
Life沿原Auth真实User/System StartCommit枚举事实；后槽7种slot/generation/kind/context/
package漂移均在暴露第一个fact前拒绝。User正控仅证明只读枚举，不授予本片kernel User退出。

Runtime复用已修raw allocation guard的同一三根genuine fixture、真MM Ready/handoff、
五页backing、真实IPC Move与StartCommit，全部沿同一原authority namespace：

| 场景 | 实际结果 |
| --- | --- |
| PM未死 | Active或foundation loss后的Unhealthy，即使PM不可用位已覆盖，也拒kernel prepare；Running current同样拒绝。 |
| Ready/Waiting child | 真实Permit Close、LA revoke后，由原formal idle入口执行实际PM D90。原MM selector先拒Live child；新kernel步骤实际freeze Ready或原WaitCore/publication真正Waiting的child，得到Killed/Kernel/ProcessExiting原fact，等待注册清零，publication保持idle。 |
| MM已经死亡 | 在PM barrier前原MM真实D90使MC Revoking；PM实际D90后仍可沿原captured lineage freeze child，不借MM Live或新MC操作。 |
| 准备后真实wake | child Waiting时prepare旧计划；沿原readiness preview/commit及publication产生真实wake，未恢复用户。旧计划revalidate拒绝且child仍Live，丢弃旧MU后fresh prepare才freeze。 |
| 原物理retirement门 | child ExitPending、MM实际Revoking，原lease retirement-ready=false，`preflight_retire(original active, actual MM termination)`明确WouldBlock。freeze没有伪造IPC receipt、Release/ACK或completion。 |

原Life已经核exact WaitId，复用其revalidate覆盖本次漂移。Root与MC join仍按原合同，
没有把本片写成完整Runtime后槽MC/Root损坏矩阵。policy/issuer、物理transport身份、FakeHS、
direct owned commit与三根Root中段的有限范围仍同[前片](20261017-ordinary-dynamic-runtime.md)。
Host不执行CSR、汇编idle栈重置或Guest，不代签生产PM typed Permit与完整机器Root角色trap。

## 同源验证与 emitted 局部证据

本机根`target/evidence/m1-20261017/ordinary-inactive-freeze-v1/`。写前登记600公开输入与
6源scope，最终6项改变、594项与`efc0cbd8`相同；没有新Rust文件或生产容量变化。
`source-final-v3.json` SHA256 `465f5018396c6f0c88365b0b83511820864cefbb4189390765470a1aea329fa6`；
完整patch26820 B，SHA256 `96df52094f462df07193a63496616a71ffcfe38945cd37fe6279efe84e1f5df1`。

| 运行 | 结果 | receipt SHA256 |
| --- | --- | --- |
| `host-v5` | formal1542pass/0fail/5原ignored/0filtered，33.95秒；actual binary fresh=false | `b5f84beb4ce4d1a819219a5535508198cb635d36db8714f7f75433f44c98683b` |
| `host-default-v2` | default1168pass/0fail/4原ignored/0filtered；actual binary fresh=false，21.11秒 | `fff0c8b7e734f659a0e0fada031285c4f080d03c590830a4f7ae74a4f126d0eb` |
| `host-c4-v1` | 无test C4 lib check RC0，无harness，8.89秒 | `a90da7354b6595c6be10fbfa295b69932c178ff93cb80982a267a1b154540b74` |
| `rv64-check-v2` | pinned nightly/formal-m1生产lib check RC0，无harness，6.83秒 | `fefb461431cf5326d26bb43130b5f68974b2bbcd56b7be98c0a7fe752cae1800` |
| `rv64-codegen-v5` | pinned nightly release/formal-m1 lib实际代码生成RC0，34.72秒 | `0d65867e6cba7da0e0ac0d0a4e8fe15b0b4f1bab442857aa2bb0a0bc0b8012c9` |

Host实际程序68533632 B，SHA256
`9399ca836e9ed332ba6b729f78842427f8e80414ff0cd0a34a4a77181dd7fb22`；request
`54c7e81c6a946eff72a383d1dbd5efcecb5bec5628c57a54f33c2a2a929d9c35`。
沿原stable/offline/locked、32 MiB测试栈、jobs2、incremental0/debug0和单一Host cache。
RV64沿原nightly-2026-07-20、自定义target/build-std，未改ABI、profile或Native预算。

实际release ASM17311883 B，SHA256
`64a85d41dcdb32ccbb4998f36bc08883c10e3f82b74548b3585c3c0a81b79c5a`；LLVM57514921 B，
SHA256 `c2ce138d30fe976521b7528e59daac1fe0b6540c86906026b8a9f54e2c2d8e24`。
解析2589条真实.stack_sizes：新增inactive progress24496 B、其caller32 B、selector384 B；
原Life producer8912、rootless624、tail336、finish448、Dynamic handler224 B，均为各自frame。
inactive progress实际保留196/196 B两个StartFact片段copy，没有20336 B enum或16项AbortPlan
副本。enum与原MM均20336 B、Dynamic18704 B、原scratch25584 B、storage30896128 B。
这些是本次lib局部frame/type，不相加冒充全路径预算，不代签linked BSS或SYSTEM/NORMAL53门。

五门完成后，两Cargo cache经lsof两次确认无打开文件，核16份实际工件摘要，保留103份
dep-info、fingerprint、实际kernel metadata及全部程序/日志/ASM/LLVM，再清理本轮
`target/m1-f2-host`与`target/m1-f2-kernel`，移除缓存原allocated合计707579904 B。
收据`cache-cleanup-v1/receipt.json`；该数不是扣除证据副本后的净释放量，未触碰其他项目缓存。

## 失败、历史与后续

- Host-v1及codegen-v1为E0277编译失败：Root termination的ledger error没有映射到KernelStatus。
  修复复用原error mapper，未改政策或测试容量。
- Host-v2/v3/v4完整1542pass，default-v1完整1168pass、RV64-check-v1 RC0，均保历史。
  v3补原MC retirement直接拒绝，v4补真实wake漂移；最终源和门以后续v3冻结认定。
- codegen-v4实际发现inactive函数frame28016 B、copy196/196/3728 B，后者来自by-value
  future producer。沿原into直接写局部MU后，最终v5实测24496 B且只余196/196 B copy。
  保留原ASM/LLVM与修正历史，不以源码意图或sizeof代替emitted测量。

下一项按[handoff](../handoff-20261017.md#接手顺序与架构控制点)接第7项原动态IPC/Device
候选和物理回收尾；本片没有执行动态IPC receipt/D130/backing Release/ACK或completion全链。
