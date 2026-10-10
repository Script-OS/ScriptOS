# B workspace 块读取失败分流复核（2026-10-04）

按已提交的`f571914b` HPA修复收据，将后续B读盘故障独立记录为[legacy-secondary-workspace-block-regression](../../legacy-secondary-workspace-block-regression/proposal.md)，四项未实施。确认失败症状和日志分支，尚未确认传输根因。本轮只读定位后冻结源/收据，不运行host、Cargo/RV64或新guest，不修改产品或原项目任务。

| ID | Task/spec接点 | 判定与限度 |
|---|---|---|
| SB01 | HPA原验收task1.4 | 已提交收据记录A NORMAL退出0及A/B MM/IP启动，仍未签完整VERIFY/B shell；本轮转引，未独立重跑。 |
| SB02 | B故障接点 | 收据中的disk1 block2144、virtio I/O InvalidArg、PM填cmp err9组成同一后续失败；原临时日志在复核时已不存在，只保全提交收据，不伪装新guest原始日志。 |
| SB03 | 真实service拒绝分支 | service_blk:423–444的transfer Err映射为该日志；不同于前面的not-ready、OutOfRange、offset拒绝及成功后的copy-out错误。 |
| SB04 | transport错误精度 | virtio-blk::reap耗尽和try_one设备非OK均可成为IoError，transfer最终也合并为IoError；目前不能区分DMA、共享queue、设备status或时序根因。 |
| SB05 | 原偏移/重装债务 | LB17已审固定GUEST_OFFSET猜测和PFN重装归D124退役；本次没有执行这些分支，不将既有债务自动等同于B故障原因。 |
| SB06 | 原formal/legacy分工 | D124拒Version1正式接线；新增项目限定保留回归的根因分流，不重复四组legacy debt项目，不把legacy升级加为C5普通用户硬门。 |
| SB07 | 当前交付 | 11份定位后冻结输入、8条复核、2条strict、4unchecked；0tests/build/guest。证据只支持来源和静态分支，不支持设备失败已修复。 |
| SB08 | 最小下一步 | 恢复同次A→B工件/日志，核传参、device-visible地址、请求完成与status后收敛最小修复；保持A控制，B shell及完整生命周期单独验收，H和普通/app/deps不混。 |

证据见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/secondary-workspace-block-20261004/manifest.json)。原报告的LB17及f571914b收据均作为冻结历史输入；验证器只读字节。source静态读取与日志映射足以拆出独立阻塞，不足以决定修哪一条driver指令。
