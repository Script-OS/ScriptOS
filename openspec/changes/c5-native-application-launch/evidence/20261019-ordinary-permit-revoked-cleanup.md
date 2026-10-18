# ORDINARY-PERMIT-REVOKED-CLEANUP-01：撤销后真实 Runtime 清理联合尾

2026-10-19，基底 `9e063bd82b7133923cb67bcc967cc6e1513ab603`。本记录只关闭该有限child，父项与更广Guest/硬件合同保持开放。

## 范围与原失败

原 World/MM actor 测试已经执行 typed publication 后 epoch/revoke、reserved failure、MC lease、StartFailed/D130、逐页 backing Release/ACK、MC retire、CompletionPendingAck及 Process ACK/同槽 nextgen。本片补 canonical caller/current 的生产 Cancel body、同一 Runtime 原 lease、PM 物理进展、parent 费用尾与晚观察者 Close 的联合执行；没有把旧机制说成未执行。

新增真实 Runtime 首次执行在 epoch-only 的首个 PM Progress 就被拒绝：seq0、AddressSpace DraftBound、原5页、HS调用0/ACK0，原 lease key1 是 AS-owned、closing=false、physical_closed=false、cleanup_exit=None，两个 Output 均尚未 Closing。原 closing-only payload borrower 在 callback 前返回 WrongState。这一动态反例保存于 failing-candidate-v2。callback 原 creator-only owner 构造只接受 Building/InitialLayoutSealed，不能证明 DraftBound，是同一链路后继静态接口不相容；该次失败没有执行到它，二者分开记录。

修复草案还暴露首 Output 后真实 idle 的交错：置closing但尚未detach的目标会先被旧generic owner cleanup选中。独立review要求补齐原typed terminal路由和实际交错测试，v5未应用，最终v6精确产品delta才实施。

## 最小实施

最终候选v2六文件：

- production_runtime.rs：原九个观察/Cancel/Close leaf只扩Host test cfg；Cancel原preflight抽唯一一次Clock。原current五元、身份/provenance/policy/shape→Clock→prepare顺序与所有业务状态保持。唯一原Close fatal调用复用既有inline invariant桥：Host panic，RV仍同production fatal。
- formal_runtime_pm_current_tests.rs：旧Move helper机械拆成publish/Receive再按原顺序调用；整个旧测试前缀160965B/63e4ab6e与已审版本精等，全部旧断言保持。只追加两个方法、四world与必要短helper。
- lifecycle_system_launch.rs：只增cfg(test)同模块只读parent `(children,drafts_remaining,staged,closing)`观察，直接返回原字段，无替代计数或RV发射。
- production_runtime_ordinary_reclaim.rs：原MC owner lookup保原key；原Term/AS/IPC/Device/ledger/Resident门全通过后，复用已有exact StartFailed witness的view_owner，配对原AS reference release preflight及单调closing trigger，再借原closing-only payload。原逐Output关闭、单unit typed detach及后续D130/backing/finalrelease保持。
- lifecycle_ordinary_creator.rs：仅同一exact witness的pub(super)变pub(crate)，全body/私有proof字段/generic custody与borrower guard不变。
- formal_runtime.rs：原资源pipeline仅交换dynamic reclaim与generic owner cleanup的先后。IPC/Device/layout仍在前，generation AS/Source/root尾仍在后；无新owner表或游标。

原release只置单调closing，无refcount/退款/MM结算或物理完成；后续拒绝保closing与同payload供重试，不声称所有失败都零效果。无新ABI/SDK/表容量、预算、LA admission、Source namespace或persistent journal。

## 四个同 Runtime world

两个新方法各循环epoch-only/revoke，分别覆盖晚caller Invocation Close在Process Completion ACK前，以及ACK/同Process槽nextgen后。原SYSTEM9/semantic adapter与原MC创建五页零staging Prepared child；typed Invoke只发布到Reserved，不Receive成Owned。revoke分支在Cancel/旧物理结算前真实Narrow复用同LA arena slot/gen+1，epoch-only不混revoke；旧LA1900不续期，新LA为不同合法descriptor与非递减Clock。

SDK Cancel→Shared decode→同production preflight/prepare/revalidate/commit与原future wake：原provider pending reservation1→0、Invocation Cancelled、同Process/epoch的StartFailed Term/无StartFact、Permit WaitSource terminal/destroy均实际核对。bad shape/wrong current在Clock前拒绝；真实preflight/bulk→park使current drift→原revalidate拒绝/abort→真实wake后重试，table/term/费用不变。

PM actual-current discovery取得同原目标。首active Progress关首Output后真实park，调用实际idle资源pipeline两次：第二Output close、原typed detach，各seq+1、HS0、原5页与parent仍charged；真实wake后Observe新seq再继续原wire。每Progress至多一个HS动作和一页，旧expected sequence重放只读；不跨idle把旧snapshot冒认为当前结果。没有在fixture插manual owner或直接调backings闭包造终局。

finite Host transport对2 Output和3 Private的十个原request各执行Release与ACK，初次Release已提交但返回uncertain，下一请求必须逐字exact重放，unique ACK数10；这是Host状态机中的真实请求消费，不称外部HS transaction trace。原MC lease/key、D130 cursor与5页身份一路保持，全部backing终局后才MC retire、页池归还、OrdinaryUnpublishedRollback CompletionPendingAck。

原PM Completion client实际Read完整1280B/保存journal/ACK，包含partial-copy拒绝、unknown Read/ACK的exact重放与custody先于ACK。Process同槽gen+1只经原Completion ACK后实际分配。晚caller Close/重复StaleHandle及真实PM bounded Receive清terminal队列释放最后Invocation ref；旧观察者销毁后不改变新LA usage(1,0)、parent原四字段的一次结算或新Process Draft。parent在所有unfinished obligation期间保持charged，物理终局才还draft；LA child退役/新Narrow与晚Close分开核对。

## 执行门

- 前候选v1两exact实际各1P/0F、1619filtered，四world含真实idle均过。v2仅恢复旧未相关测试的一处17B限定名拼写，五源与全部新增方法/helper逐byte同v1；不把历史exact追绑v2。
- 十一Host profile已实际完整通过、0F/0filtered，旧Counter/reasons/shouldpanic/次数精等，77实际保存exe/.d/Cargo/Running保留。最终v2对此唯一未编译文件差异的107个local `.d`及有限runtime/五子Cargo输入追踪另立rebind记录；原receipt/714不改，不冒称fresh-v2。该有限依赖重绑定已获独立接受；自动删除的原child临时源/未独立留存child stdout限制保留，不重建旧输入。
- fresh producer20calls/Native13已RC0/234.32s，source712/714稳定，原188 before/after metadata精等。root与review独立实际重hash185个公开输入，3 opaque只stat；核验后lsof空才清2052321869B自有Native cache。68原rlib/rmeta现仅历史pin，117公开输入/3 opaque metadata和全部产物/证明继续保留，不追改原receipt。
- 双Kernel各原54 runtime+bootstrap1+restore1完整门均过；runtime最大248400/507904，bootstrap System64192/Normal64032<=65536，restore0。16ELF相对175：13 Native whole-file全同；两Kernel.text各+278，Boot.text−52/.rodata+16，全部.data/.bss尺寸不增（Kernel30908416、Boot2996016）。预算/unknown/递归门不改；静态成本不等于HS/运行峰值。
- strict SYSTEM9 RC0/230.28s：GDB0/QEMU0/nonTimeout，原300timeout不变，9 canonical Ready request/reply同frame/sepc+4，placement+postrestore+finish共21events，inputs稳定。仅九Ready scope，不能代签ordinary cleanup或full Guest/M1。
- 最终fresh full unfiltered SourceCaller用v2及新producer真实编译执行，932.66s（test913.25s），原1618 rows+新2=1620 rows，1615P/5原I/0F/0filtered；原全部Counter/reasons/shouldpanic/次数精等，全部6源及新manifest在实际.d，Cargo artifact/Running/保存及实际binary均核符，22公开输入重核/opaque2只stat。两个新method各执行一次覆盖四world，旧被恢复拼写的provider IPC方法及所有旧World亦在完整roster中实际通过。

## 失败与保留边界

E0596、Endpoint名称/Execution Eq以及私有witness E0624是新夹具编译失败，0rows；Frozen probe失败与真实WrongState执行失败单独保留。错误的启动前runner baseline路径在Cargo前退出，无request/no executable，不能称编译或执行失败。旧17B拼写偏离、prefix审计拒绝和精确回退保留前后候选；所有有效失败/可执行文件/.d/日志/request/source714冻结保留。

agent没有读/hash外部opaque Source/raw/private handoff/keys或Guest argv/env/provision payload；原producer/verifier/编译Rust parser内部消费，agent只核公开metadata/events/产物与允许的repo fixtures。Host Clock、Source呈现、HS transport和user-copy seams明确；本片不声称hardware trap、实际PM server binary与Guest清理联跑、HS峰值或完整M1。159 source/coordinator/escrow、184 Reply尾、provider/owner-client/bulk/Device/Unhealthy/persistent journal、父7/8/F2/DYNAMIC/M1保持开放。

本轮本地证据目录：`target/evidence/m1-20261019/ordinary-permit-revoked-cleanup-runtime-v1/`。保留全部实际失败与前后候选；仅第183有限child可据本片关闭，不回填更广验收。后继按既有184核当前PM Reply已知到期Close/unknown exact与真实Kernel ReplyAvailable/production Close及继续Receive的联合证据，先核当前实现，不把历史活锁诊断当当前缺失API。

## 原始证据索引

- `candidate-v2/freeze.json`：120271B / `7481485318501fbe7271eed9c3b5cdcac26068822ece74454803be0fd6f0a8c1`。
- `failing-candidate-v2/freeze.json`：118866B / `992059afbe3f380ec86818cd6d2e3375a7a8059dcbfce9bd80b4869e4f693894`。
- `source-caller-full-audit-v2.json`：2035B / `74b49e8831e55a393c4491d0bb4a57c9b11779a33964e46869f437f0eeea5d2a`。
- `final-host-audit-v1.json`：19101B / `3bc436435d890a08630fb97bfbf15be3d0a3b29e1f67e94f6b13d37d4d897ad6`。
- `host-final-dependency-rebind-v1.json`：1240B / `77e8df359901e86f72755825a8ecea33f5cea4d43adf96f589b1f3d71c245dbe`。
- `producer-native-audit-v1.json`：36924B / `1c5adce3840c04222f7e9f78823bf2921574ffa8247b51ab157b0036bb72a55d`。
- `native-all-inputs-audit-v1.json`：48521B / `2b695ce6ddb368d2ccb3ac08e59cb54963f59f6deb512a80866a4072b52bda42`。
- `linked-cost-summary-v1.json`：10620B / `90d0b4637273a2b4c25037650a6a379ff0a79273f21555d9450ba70c83cbdc9d`。
- `system9-audit-v1.json`：1034B / `9622dfc1567aa69ea5443efb01348c1dc35d42ccb45c0f7daed57d5b307b9fc6`。
- `ended-native-cargo-cleanup-v1.json`：20527B / `85f354f27aaea0068bcd39c08593821817800366b824d9c610ec4de59f1f8dcb`。
