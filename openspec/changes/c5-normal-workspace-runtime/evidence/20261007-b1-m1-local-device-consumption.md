# B1 M1 local Device 同源消费

实施前固定 Git `01f97c024f268ff859620a0d0de78ddf4a57f77d`，origin/main 已精确确认同 SHA，原 C4 2.3.2.3 独立验收2641 checks/0fail。本记录闭合原2.3.2.4；原2.3.2/2.2/2.3/2.5保持开放。

原 `rebind_formal_current_driver_root` 已从同一 retained source/blueprint/inventory 核实际 role4/5，因此 NORMAL3/Assembler 不会凭旧 Block index 进入 native driver dispatcher。剩余 handles/class/shape/binding helper 仍只按 index3/4 选择；纯 shape 或资源 fixture 下的条件接受不是 native grant、设备越权或 guest。原 MM row/op/DMA key、provider contract 与实际 Device/页/resident/profile/custody 门仍有独立检查，不宣称仅改 selector 就交付全部 DMA owner。

范围是 `formal_active_driver_root_handles`、`formal_ordinary_device_class`、Device request/Wait request、binding 和 `resolve_formal_ordinary_device_wait_authority`，共同沿原 ledger 取实际角色；原 native driver rebind、dispatch ACK、Device Wait preflight/commit/revalidation、MM pinned proof 的 selector caller 必须同源传参。Block/RNG Received 分支也要共同核 caller/provider 存在和实际 role，不能由原 C4 非provider分支的 local index 匹配代替。SYSTEM3/4 保留原 Block/RNG 合同，NORMAL3/role11 与 missing source拒绝；合法 single source 继续原受检 roster，Err 不回退 None。

保留原完整 StartFact/receipt、BootRoot native rebind、当前 HandleTable、Device class/driver/lifecycle epoch/workspace/address-space、revocation/deadline、Wait source、MM sealed profile、实际 resident/DMA 页与 custody 门。低层 host transport fixture 有 User 或任意 identity，不以其 trusted root index 声称 native source 已认证；测试投影和原 owner 执行分层验收。无第二 source/role/device owner，不混 source producer、唯一资源 freeze、原2.5或 guest。

控制需以同最终测试恢复旧 selector/Received index 决策作因果 red，并核 SYSTEM driver正例、NORMAL/missing source拒绝及旧单 kernel Device/Wait/IPC 漂移控制；全 host suite 与原 RV64 库分别验收。仅完成并固定推送本子项后再决定是否具备关闭原2.3.2的完整条件。

## 已交付实现与控制

六个原 Device helper 接收原 `BootGenerationLedger` 首参。handles/class 沿 `runtime_root_role` 选实际 Block/RNG role4/5；DescribeBlock 同样核实际role4。Received 先从同一 ledger 取存在的 caller/provider role，再派发 MM/C4/Block/RNG；Block caller 必须实际Raw role6，RNG caller 必须实际Entropy role7，原 decoder 和错误映射保留。没有 role→local index 转换；数组里的固定合同位置只用于取 canonical role。

原 native driver rebind 继续保留实际role4/5门。dispatch 在 rebind 后、request/ACK binding validator 前借用同一 ledger；DeviceWait preflight 将原只读借用移到首次 Wait validator 前，commit/revalidation 和 MM pinned proof 使用已有同源借用。完整 StartFact/receipt、live table、Device class/driver/epoch/workspace/address-space、唯一handle、revocation/grant、deadline/Wait source，以及 MM sealed profile/resident/pages/DMA/custody 门保留。原36个 runtime struct/enum block 字节精确同 fixed parent，无新增持久身份、context或owner；这项文本核对不是 parser/语义证明。

新增四项 formal-m1 host 控制：SYSTEM3/4 的 selectors、ACK/Describe/Wait shape，并组合原 User DeviceBinding/HandleTable/Device/WaitCore fixture 实际 resolve、阻塞、readiness 和取结果；NORMAL3/role11、缺失source和不存在的index4拒绝六helper；SYSTEM实际Raw5→Block3四个wire operation、Entropy6→RNG4单个wire operation及错误caller/provider/delegation拒绝；NORMAL不存在的driver/Raw/Entropy不能由合法wire补出身份。SYSTEM的原 User StartFact不被本测试认证成 published M1 BootRoot；Received fixture只验角色与wire，未实际转移 Buffer/custody。missing source来自空ledger，foreign/stale retained source继续受原getter和既有suite控制，不宣称新增四项逐个覆盖所有来源漂移。

因果 red 只恢复 fixed01f handles/class两个selector和Received原函数。两个selector的唯一适配是未使用的 ledger首参，移除此参数后逐字等于parent；Received完全逐字相同。六helper及native参数传递、最终测试、其余source/nativeowner门保持。恢复三个最终函数可还原字节精确的最终runtime。不是整个parent production prefix，也不声称全部三个函数未经适配。四项normal filter真实执行：新Device负例和Received负例2 failed，既有MM/C4两对照2 passed，RC101；前者在NORMAL3返回旧Block handles，后者接受NORMAL3/fake caller5的DescribeNamespace纯shape。原nativedriver/provider门仍在，不据此声称设备越权或guest失败。两项归档red exe各真实执行0 passed/1 failed/RC101。

最终 M1 suite 1172 passed/0 failed/4 ignored，默认1060/0/4；原nightly-2026-07-20与 `targets/scriptos-rv64.json` formal-m1 release kernel lib、scoped rustfmt/diff-check均RC0。23次归档实际exe定向执行各1 passed/RC0：新4、两配置原Device/request/wire/Wait与Endpoint七项共14、既有M1 MM两项/C4两项、原pinned proof源码断言一项。后者是实际运行的include_str断言，未执行DMA owner；不同fixture的owner执行不合称native M1。库不是两份local kernel ELF或guest。初次 --lib --no-run 编译RC0，不计测试执行。

656 repo输入冻结，除本runtime外compiler相关repo字节精确fixed01f。final72 raw depfiles/1036项target-state union（177repo/859外部hash-only），red49/521（177repo/344外部hash-only），missing均0；包括初始no-run的缓存依赖状态，不是进程读文件trace。最终runtime910153B/SHA256 `94e1ae187b331a0508364d75561971093d7ec6210374cd382e67f355ed6bf1dc`。M1实际exe49800216B/`57b041e72378cb927eaa37a2892d6d5a26b428ba991b4a1f25a5ac21982b18c4`，默认41083720B/`70be8eedaf3ac589c73bfb14495acc7ca66c46f9c0bbc424eabebf3ecaf02417`，RV64lib23011718B/`b2bebd4a999298263a13fc12bd4babfa1b69d423ef9bb1b80da8b8e75803e83c`。

[完整输入、实际binary、日志及逐成员manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-local-device-consumption.tar.xz)保存fixed/final/red源码、raw deps、版本、23 green/2 expected-red执行、scope核对和fixed01f独立parent验收。只关闭2.3.2.4；whole2.3.2剩余Start/Invocation Block/RNG shape、Receive RNG descriptor重核、Reply decode、Entropy WaitMany的同源合同完整清点仍待交付，再决定关闭条件。完整source/producer/resource/2.5与两个guest继续分别验收。

两项OpenSpec strict校验RC0。保全制品、hash、日志、输入和raw deps后，仅清理本项Cargo target：723文件、749998242 logical B/770195456 allocated B（约735MiB）；未清理reviewer或其他agent目录。

独立review只读核同最终source，34 checks/0fail、实际测试0：六API全部13个production direct calls同源传参，四semantic helper之外的production remainder按明确ledger变换归一同parent。该收据已纳归档，source范围证据不替代执行验收。Luna清点六helper58 calls（shared6/native7/test45），44个原调用无遗漏；跨文件Received共15（runtime13/C4 test2），driver rebind2。保留仅runtime范围的v1，v2另核两C4文件精确fixed01f；这是有限源码清点，不是动态trace。

归档31270104B/SHA256 `7dbd7557a5744f5e2a8bf879b36a6f3fd214ea1876fc892740a86a123c5c3922`，543 regular members/542 payload files/203514708 payload B；所有成员字节与manifest完整回读相同。
