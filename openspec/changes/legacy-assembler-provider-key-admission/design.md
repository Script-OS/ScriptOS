# Design: 在旧有限表示内消除无法撤销的输入

旧 registry 的 `(name, kind)` 只有一个记录；图内全部条目共享 ASM_PID。给条目各自设置 reg=true 不会产生独立注册，重复覆盖也没有可供 L-Raise 恢复的前一个 owner。按表顺序推导 provider 名同样无法证明它与实际最近注册一致。

最小方向是沿原有界 graph/package 检查先拒绝歧义输入，不为已被 D71 取代的平面键新增条目级 owner 协议或覆盖栈。检查必须先于旧图删除和任何新注册；失败不得撤掉已生效图。已有 scratch checkout 会覆盖图字节，实施须重新核快照、容量、包读取失败及旧/新提供键全集，不能把逐条 register 返回 Success 当全图准入。

本项不假定旧格式已经规定重复键非法，而是修正“格式接受后 effect 无法按条目撤销”的缺口。拒绝时停止本次更新/保留诊断及旧图；成功路径不引入自动重试或 fallback runtime。一个条目的旧 revision 与新 revision 先后提供相同键属于原替换场景，不等于两条存活 entry 共享键，必须保留其成功控制。

实现先将图内 name/revision 复制到原有有界数组，再对变更或新增条目完成 package 与内容 checkout，把已验证的 `Entry` descriptor 保存在固定 `MAX_ENTRIES` 数组；同 revision 条目复用现存 descriptor，不重复读包。准入检查拒绝重复 entry name、同包重复 p 键以及跨 entry 重复 p 键。任何拒绝直接返回，旧条目表和注册表未被撤出或覆盖；成功时在旧效应撤销后装入已验证 descriptor，随后沿原注册/绑定与 L-Raise 逻辑继续。整个新图检查不从会被 checkout 覆盖的 scratch 重新读取图字节，也不新增持久 owner 或效应日志。

验证包括：两个不同 entry 同键被挡在 effects 前；移除/失败不能污染另一 live provider；唯一键的失败回滚保持原 provider；更新和冷装配使用同一准入；容量/无效包/重复列表检查有限终止。当前 host 会接受歧义图，是缺陷观察，不是未来拒绝测试 PASS。只核旧 retained 入口，不扩展真实 IPC caller 授权、正式多版本或普通应用解析。
