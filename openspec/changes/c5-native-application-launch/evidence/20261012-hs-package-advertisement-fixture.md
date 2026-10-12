# 2026-10-12：HS Package advertisement 夹具修复

本片仅实现tasks 6.2（review v315 D2），在D1独立提交后修复原cfg(test)夹具。
登记前完整旧文件与670语义输入保留于
`target/evidence/hs-package-advertisement-registration-v1/`。before.json为111976B，
SHA256 `4aaba834b6431434e4e6f51e221a59be2f41f2ce28711df27cf65cf370f99907`。

原Package advertisement正向operation mask从3同步为原validator要求的31。
同一原测试新增只改变mask的旧3负控，明确要求BindingRequest返回Shape，再由
原parent owner拒绝；SYSTEM同身份更新成功、错误inventory/epoch/identity、NORMAL
合法request但实际owner拒绝、NORMAL无exports有效，以及其他owner替换拒绝均保留。
生产exact-mask/current-owner校验和原D1夹具不变，没有新增工具或授权入口。

fresh `hs-package-advertisement-host-v1`复用同一未改的Host硬件adapter，完整原模块
无过滤执行：default138/0/0、c4 153/0/0，RC0、输入稳定。原D2两个失败全部消除，
原通过项保留。receipt为149609B，SHA256
`4c8c6d2e9ea56fbc6ecf4888e2806cba7dbb37a4c4c2391a052c7511e46c0fca`。

唯一语义输入变化是原`local_workspace_binding_tests.rs`，其导入受原test/c4 cfg约束。
Root保留完整输入、实际测试程序和日志pins并核两处生产validator逐字不变。
本片只关闭夹具债务与原HS aperture Host门；没有新Native/Guest执行结论，不代签
ordinary MM full-input/Begin/Query/Cancel、实际AS/Source lifetime、登录或M1。

Root acceptance为3756B，SHA256
`622102fc531f2ef8db4a69229a7b4303a06793dbc49d8a8c9ec63a158eb917ac`。
独立review v319接纳本D2有限项和完整原HS default/c4 Host门；完整旧夹具、唯一
test-only差分、实际程序/日志与所有原通过项均保留。报告为
`target/evidence/root-f1-boot-issuer-joint-review-v319/d2-full-hs-pass-and-ordinary-mm-next-gate-review.json`，
18729B，SHA256 `5364ceca379c5e71c73ceedfbf878c6987fffec6543649e672da456da530b05d`。
