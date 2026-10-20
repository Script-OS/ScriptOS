# zinit参考价值与复用边界

> 2026-10-03，用户明确：以整体架构契合和降低复杂度为准；若不适合或需要大规模改造，仅参考即可，不要求直接使用。核对[上游固定commit](https://github.com/threefoldtech/zinit/tree/8128af403539dd5202ec4f00b86149cf7ab1c6ce)：`8128af403539dd5202ec4f00b86149cf7ab1c6ce`。本轮只读源码，未编译、未vendor、未安装或运行上游程序；不能据此宣称ScriptOS兼容或节省了多少实现量。

## 1. 选择

**当前以架构参考为主，不把zinit移植作为默认路线或M1前置。** 已核对的源码显示平台调用与服务状态/推进逻辑存在交织，直接采用需要修改进程、等待、runtime、Ready和失败策略，尚无证据证明整体移植更省事。BP1/BP3按ScriptOS现有合同继续实施，不要求先做移植试验。

可吸收小服务声明、目标状态与实际状态分离、依赖就绪后推进、服务观察和有界停止等设计经验。若后续发现某个可独立分离的算法或模块，且少量适配即可降低实现与维护成本，可以局部复用；不能为了复用而扩大OS能力、改变权限边界或引入长期兼容负担。

这里的PID 1对应上层init职责。在SoS中首个VU生命周期根仍为PM，默认loader是workspace就绪蓝图最后启动的普通服务；它不替代本地PM、MM、Audit或assembler。OS依旧允许下次换另一实现和另一配置格式。

| 路径 | 结论 |
|---|---|
| 参考服务模型与依赖推进 | 当前采用；按ScriptOS合同实现必要部分 |
| 局部源码复用 | 可选；先确认独立边界、少量适配和净维护收益，再随原切片引入 |
| 整体裁剪移植 | 当前不选；不作为BP1/BP3硬门，也不要求先证明它失败才可继续实现 |
| 为运行原版补Linux/POSIX/Tokio兼容层 | 不进入M1 |

## 2. 已核对的源码事实

下表是限定文件的静态证据，不是上游全量质量评估。

| 源码 | 观察 | 移植影响 |
|---|---|---|
| [Cargo.toml](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/Cargo.toml) | Tokio full、nix、command-group、serde_yaml、sysinfo及socket/RPC相关依赖 | 原crate没有独立的ScriptOS/no_std后端，不能只改target就宣称可用 |
| [config.rs](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/src/zinit/config.rs) | Service配置、YAML文件读取；目录读取遇到坏文件记错后继续 | 可复用配置组织经验；我们的选定整图应在副作用前完整验证，不能跳过坏节点继续 |
| [state.rs](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/src/zinit/state.rs) / [service.rs](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/src/zinit/service.rs) | Target与实际State分开，存在Blocked/Spawned/Running/终止结果；结构绑定Pid/WaitStatus和watcher | 参考状态划分，按exact实例与原owner事实表达；不是不改即可独立复用的纯库 |
| [lifecycle.rs](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/src/zinit/lifecycle.rs) | `can_schedule`等待依赖状态；`watch_service`管理启动/退出并对非oneshot循环重启；`test_service`缺test即成功；power路径sync/reboot | 参考依赖推进思路；Ready、失败策略和power边界不能直接沿用 |
| [manager/mod.rs](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/src/manager/mod.rs) | waitpid、进程组signal、宿主Command/FD、异步日志读取及`/etc/environment` | 整体移植需替换宿主进程后端，这正是适配成本来源；不在SoS模拟裸PID权限 |
| [ord.rs](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/src/zinit/ord.rs) / [types.rs](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/src/zinit/types.rs) | 依赖表示和观察模型也含Arc/RwLock/Tokio，退出排序使用内部dummy root | 参考所需图/观察逻辑；内部辅助节点不成为OS服务，队列与表必须有界 |

上游[LICENSE](https://github.com/threefoldtech/zinit/blob/8128af403539dd5202ec4f00b86149cf7ab1c6ce/LICENSE)标明Apache-2.0。实际引入源码时一并保存来源版本、原许可/适用声明和修改清单；本轮只保存链接与分析，未复制源文件到产品代码。

## 3. 在ScriptOS中的落点

默认loader沿用已有组件提供的能力，不做通用兼容框架，也不新增daemon。下面是实现所需的操作边界；无论参考设计还是局部复用源码，都按这些边界工作，不分配新的OS opcode：

| loader需要的能力 | ScriptOS来源 |
|---|---|
| 读取选定配置 | assembler在本次loader Namespace上交付exact只读范围view；无需遍历`/etc/zinit` |
| 启动服务 | 已批准exact Action和EntryContract → assembler LaunchOperation → PM StartCommit |
| 等待与观察 | 既有typed Wait、clock、Ready/Completion/endpoint死亡；本地有界事件循环 |
| 停止服务 | 向原owner发Stop并观察终局，强制收尾仍由PM/D90执行 |
| 输出与诊断 | 显式ByteSink及有限诊断状态；不使用`/dev/kmsg`或从日志文本判定Ready |
| 整机关机 | 仅消费关机编排上下文并完成图收尾；最终ResetCommit/SRST仍由HiveBase持有 |

M1以已有单Thread Native等待循环承载这些操作。局部复用若引入Tokio full、Unix socket/HTTP proxy、sysinfo全机扫描或进程组模型，通常已超出小范围适配，维持仅参考的选择。纯Rust也不自动等于目标兼容；真正引入的依赖才需要对应构建与运行验收。

## 4. 必须保持的语义差异

- `exec`最终绑定exact Action、参数和明确能力，不能把任意路径/命令字符串变成可执行权。用户可读配置形式与guest执行编码分别评估；不承诺兼容上游全部YAML字段或引入shell执行器。
- 本系统`StartAfter`只排序，`Requires`还要求Ready和失败传播。上游`after`等待服务运行/oneshot成功，不能按字段同名直接映射为本系统纯排序边。
- 启动成功仍不等于Ready。Ready必须来自provider的typed事实；缺少probe不能自动视为就绪。oneshot若承担持久业务，退出码不能代替owner receipt。
- M1保留失败停受影响依赖、显式恢复；不采用非oneshot自动重启循环。loader及其普通服务仍按D139的BoundToLauncher/PM收尾；上游PID 1孤儿回收不搬进loader。
- 图内缺provider、循环、超限或错误配置在launch前拒绝。配置与loader版本由assembler持久固定，next-boot发布/last-usable不转交上游动态monitor/reload机制。
- 停止依赖按I2保留raw/Audit/transport直到最后需要的收据，不直接照搬反转after后sync/reboot。loader退出不能代签Clean。

这些差异已来自D135/D139和M1边界，不新增用户业务裁决，也不把上游配置升格为OS强制格式。

## 5. 对实施切片的影响

BP1继续固定格式无关loader入口、默认DAG codec及正反向量；BP3继续实现最小有界推进和真实typed服务consumer。两者可以直接利用上述设计经验，不再以zinit裁剪、目标移植构建或同一上游核心复用为前置。

如果实施中选择局部源码复用，在该切片内说明上游文件/版本、保留与改动范围、引入依赖和实际收益，并验证目标构建及受影响语义；若需要大规模改写，则停在参考层，不另开移植工程、不阻塞原切片。仅参考时不要求为第三方代码补无关测试。

BP2配置持久、BP4默认图与BP5恢复的owner不变，仍为原5个BP切片/全体46切片。验收继续针对本系统的权限、Ready、依赖、失败与持久合同，不针对“用了多少上游代码”。没有源码引入、编译或运行证据。
