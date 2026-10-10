## 原owner与提交边界

`rng-driver::serve`在设备批次成功后推进batch_sequence，再提交ReplyCommit。
ReplyCommit允许Success、Cancelled、DeadlineExceeded、StaleHandle和AlreadyCompleted收敛，
没有consumer Take/ingest证明；这些终态不能分别代签已交付或未交付。transport reset才推进
source epoch并清零sequence。driver不回滚、补发或重放已生成的批次。

原core只在未初始化source及更高epoch首次观察要求sequence 1，已知baseline却允许forward gap。
首项未观察不意味着source health失败；健康首见sequence 2可以成为原双批seed证明的起点。

## 最小转换

两个首次观察分支沿原health/digest screen接受非零sequence：1为正常baseline，大于1标为gap，
仅建立PendingSeed。只有同epoch的checked `last_sequence + 1`才能完成原seed pair。
更高epoch仍清空旧digest ring；已seed后gap仍停止输出并原子重建，不放宽hard reseed门。
旧epoch、duplicate/backwards、zero、overflow、digest replay和真正health failure仍拒绝，
当前epoch quarantine不能由后续同epoch健康批次解除。

ProviderLost是实例终态。原先零元数据先返回InvalidEpochOrSequence，可使source_failure把Lost
改成Quarantined；把Lost检查移到零值检查前即可保留原ProviderLost错误路径，随后更高epoch双批
也不能恢复。普通source的零值语义不变：零epoch不建立baseline，非零claimed epoch的零sequence
quarantine该epoch。生产Entropy client在source_lost后停止ingest；这里修复core契约，不推定该
缺口在Guest可达或已发生。

不新增source、service、wire字段、authority、ring或reset路径。唯一协议权威为RandomInterface
v1.1 §7，内核架构正文同步其边界。

## 验证边界

六项新增对抗用例覆盖首次2→3、更高epoch4→5、首见gap健康筛选失败、首见MAX拒绝回绕、Lost后
零元数据仍终态及普通零元数据拒绝。原测试继续覆盖已知gap、重复、回退、replay、epoch重建、
输出门和counter耗尽；完整Host与production输入另行绑定。

reviewer v182是公开源码审计：原retention receipt 31543字节，SHA-256
`c257eebaa63b720c3f62e0d7781175604a124b64c3a8781810321e873667cfe1`。
它以及Host状态机测试都不证明某次真实batch丢失。Guest尚无独立丢失事件绑定，不归因重启。
