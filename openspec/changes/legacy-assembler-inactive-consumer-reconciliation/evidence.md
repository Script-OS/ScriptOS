# inactive 消费者恢复证据

## 实现

旧四槽 `Entry` 表和新图 preflight 的 `prepared` descriptor 已在移除旧 provider 前保留需求键；`remove_entry` 也保留消费者 descriptor 并标记 inactive。`reconcile` 现在区分同 revision 的 failed、无关活跃和 inactive 条目。failed 不自动重试；活跃未动条目继续跳过；inactive 条目只在本次显式图更新中、其需求已由前序条目/系统 provider 或自身即将注册的键满足时调用原 `re_attach`。缺依赖时继续 inactive，不让 `re_attach` 把依赖缺失变成 L-Raise。未增加持久图、owner 或后台重试。

## 宿主与目标构建

- 新定向 runner 从当前 `service_assembler.rs` 精确摘录原函数体，复用原 store/registry/VA adapter。18项测试通过，其中新增8项覆盖：三层链的新 entry/改版 entry 键交接、跨次 provider 返回、持续缺失、failed 不重试、共享需求、有限旧绑定环、无关活跃条目零重复 checkout。成功场景比对热更新与同图冷装配的活跃键和 used 绑定/provider；失败历史状态不要求与冷图逐字段一致。
- 把同一 runner 的生产源码换成 `git show HEAD` 中修复前版本，仅在临时 fixture 执行：18项中6项按预期失败，分别命中新 entry 交接、改版 entry 交接、跨次返回、共享需求恢复、有限环恢复、无关活跃条目旁的消费者恢复；持续缺失、failed 不重试与旧控制保持通过。该负向不是修复通过证据。
- 原三个宿主回归单独复跑：传递撤出10/10、revision 替换15/15、provider键准入17/17通过；三组共享旧10项，不能相加称42项独立用例。
- `service-assembler` RV64 release 构建通过。隔离工作树中完整构建kernel、全部service/app、boot与host `fatimg` 通过；源只含已提交基线和本change的装配器改动，未采用另一位agent尚未提交的网络服务修改。

## 真实 guest 与限制

隔离 `run.sh` 的真实QEMU日志出现`F1 OK`、两轮H结果及`H OK`、A/B双SRST后的`F2 OK`，无PANIC。F1场景是原有图更新链，证明回归未破坏该链；新增的inactive恢复组合由上述同源宿主fixture覆盖，不能把F1日志冒充这些组合的guest实测。

runner最终退出1：H指标行与timer/UART输出交织，日志残留`os-services] service-pm: H metric assert: virtio throughput_bps 40513 > simulated 3305`，缺固定的`[sos-services]`行头，原checker报未找到指标行。这是本项以外的日志/判定问题；QEMU已自行完成双guest收口，不记为完整runner通过。B NORMAL读盘、普通登录/shell、`/app`、`/deps`及formal typed AssemblyRevision继续独立验收。

`rustfmt --check`、`git diff --check`、OpenSpec strict通过。专用Cargo target与隔离工作树在验证后清理。
