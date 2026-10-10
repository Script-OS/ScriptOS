# B1 Device publication 补验复审（2026-10-05）

接受 `a02c8494` 对原B1 shared画像的限定修复：SYSTEM block/rng seed必须持有一个对应class的Device publication，其他启动条目拒绝Device。它补齐D139 §2.3要求；真实签名InitialHandleIntent、DeviceHandle铸造和双VM启动仍由B1 2.2/2.3完成。

| ID | Task/spec接点 | 审计结论 |
|---|---|---|
| BD01 | D139 §2.3；B1 2.1 | block/rng自举输入要求machine-approved exact DeviceHandle；原constructor只核已有Device的class，完全缺失仍通过，原正例也没有Device。补验解决此漏验，未扩展runtime授权。 |
| BD02 | machine root profile | 原MachineBootRootProfile::is_well_formed已拒绝超过一个Device，验证非零resource digest、已知rights/activation revision及class对应块namespace。新M1层只要求存在性与role class，不复制第二份Device authority。 |
| BD03 | M1 role与隔离 | has_device_publication必须与SYSTEM block/rng对应；原class过滤与非driver DMA拒绝保持。normal及其他SYSTEM entry无Device；不改变固定9/4 roster、StartAfter、Foundation/seed语义或kernel revision绑定。 |
| BD04 | executable正反输入 | 正向system fixture给block/rng各一个Block/Entropy Device；逐一删除而保留合法旧root set时M1构造拒绝，normal Device负例仍拒绝。单一M1测试内多个assert不计成新增测试函数。 |
| BD05 | 同源独立host | 固定候选Git冻结86份shared输入；直接rustc默认配置编译RC0，实际boot_policy模块11/11通过，完整222仅list、211 filtered。初次harness cwd错误RC1与修正日志都保留；无Root boot-handoff/cross/guest执行。owner 11/12日志单独归属。 |
| BD06 | 提交/任务边界 | 候选仅boot_policy.rs和原B1证据2路径；B1 2.1保持值层partial，2.2/2.3仍open。M1 digest没有进入签名生产链，不以本项宣称真实双kernel/source lease、Ready/失败交接或用户登录、shell、app/deps已完成。 |

候选源码SHA256为`8e940fca5ca11fc975617810d2e171711963dc51b14a9eed13af4bb345451c92`；原边界与当前补验共同保存在[便携收据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-device-publication-20261005/README.md)。前一轮[身份合同报告](20261005-m1-identity-contract-review.md)是其固定提交的历史checkpoint，这次新增Device存在性更正不覆盖其原11项执行记录，也不重新签署尚未交付consumer。

整体OS审计继续。架构债务计数缺陷由独立P2处理；真实808/800、624/610的最新default/details仍RC1，修复不能抬高baseline。正式profile/签名/新盘重启与普通登录/shell/app-deps沿原任务取真实证据。
