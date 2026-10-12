# 2026-10-12：HS M1 synthetic issuer 夹具修复

本片仅实现tasks 6.1（review v315 D1）。原M1 synthetic helper复用的generic root
仍填ABI1，且SYSTEM assembler没有M1 roster要求的唯一SystemLaunchIssuer。
固定父提交与READ候选均复现default1/c4 10个测试在该构造处失败。

登记前完整旧测试及670语义输入保留于
`target/evidence/hs-m1-synthetic-issuer-registration-v1/`。before.json为111500B，
SHA256 `740f31b3c1708634cafa87b93374bf5cc986087205c91126da5ea63ec0088a66`。

只在原M1 helper将root ABI设为当前常量，并给SYSTEM assembler配置一个原handle：
issuer使用该root的workspace/generation/role/ABI/execution class及正额度。原helper
没有其他assembler handles，使用连续index0；真实机器的初始handle布局保持不变。
NORMAL仍没有issuer。原generic root、生产policy/parser/validator均未修改。

同一正向helper派生五个负控：缺失、重复、错成员issuer、旧issuer ABI和旧root ABI。
错成员issuer绑定Audit自身身份，保留Assembler合法issuer，使BootServiceSet接受
有效root，再由M1 roster拒绝；缺失issuer同样须到达该晚门。重复与ABI失配由原root
validator拒绝。另用NORMAL自身identity/plan/index匹配的合法issuer，先由
BootServiceSet接受，再由M1 NORMAL roster拒绝，覆盖NORMAL禁止issuer的边界。
正向SYSTEM/NORMAL与原控制/认证/source测试完整执行，不手造新的授权路径。

首次`hs-m1-synthetic-issuer-host-v1`实际无过滤执行，default138/0/0、c4 151/2/0，
输入稳定；但review v317发现错成员负控同时删除Assembler issuer，可被缺失门遮蔽。
原执行回执保留，按同一任务修正该负控并补NORMAL晚门。

fresh `hs-m1-synthetic-issuer-host-v2`沿同一未改的Host硬件adapter，无过滤执行所有
原模块，输入稳定：default138/0/0、c4 151/2/0。修正后的六负控两组PASS，原D1
对应11次失败全部消除。整组RC101，剩余两个失败均为未修改的D2 advertisement
夹具，不改记为PASS。Host receipt为149587B，SHA256
`77471e09c370cfa11563b41f1e592428d9a06efabe525ad75e3bd944a33d9e6a`。
登记后的唯一语义输入变化为原`boot_store/m1/tests.rs`，其导入受原cfg(test)约束；
本片未修改生产实现，不执行新的Native/Guest，也不关闭D2、ordinary MM或M1。

Root acceptance为4511B，SHA256
`aeaf727701192f0a05eab9b23aa2f7a3c889de19679e2dae096e7656297a33a2`。
独立review v318逐项核对完整旧夹具、修正后的负控、实际两份测试程序/日志与source
差分，接纳本D1有限项；报告为
`target/evidence/root-f1-boot-issuer-joint-review-v318/d1-synthetic-issuer-fixture-finite-acceptance-review.json`，
11756B，SHA256 `652ba2d7189c66c1128490805a4234a3aa8a8b6a6f2c8cef9e000d2901ec7ec6`。
