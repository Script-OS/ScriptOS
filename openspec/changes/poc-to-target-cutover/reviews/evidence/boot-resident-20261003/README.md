# Boot resident 容量与物化审计证据

基线 `2905e7d0ccf6cfc042fdf8ad04ce417e8e52c6b0`。[逐项报告](../../20261003-boot-resident.md)核对22项 task/spec；确认内容提交前 BackingLive 经 materializer 使用的 cleanup trait 被固定 Scrub 拒绝，已立[限定修复项](../../../../boot-precontent-backing-cleanup/proposal.md)，PROPOSED、修复未实施。

## 来源与完整性

- [baseline-inputs.json](baseline-inputs.json)固定81份输入的 Git blob、SHA-256 和字节数，含完整54个 kernel source 输入；[source-slices.json](source-slices.json)绑定9份逐字节 Git 行切片。行号按物理源码，Atlas scoped 结果只作定位。
- [inventory.txt](inventory.txt)与[test-preflight.txt](test-preflight.txt)是原声明库存，不是执行证明；[copy-inventory.json](copy-inventory.json)保全58份原文件复制身份，原日志未重排或改写。
- [test-summary.json](test-summary.json)从实际 stdout/元数据派生。`runs/`保存42份既有 host 原文件，含10条命令、env、UTC/RC、stderr warnings、实际声明/结果；不是整个 kernel 测试集。
- `observation/`保存三次隔离运行的完整 stdout/stderr/meta 和唯一源码 append patch；[fixture/source-provenance.json](fixture/source-provenance.json)核53个未改 kernel source 副本与同一基线，另一个 gateway 文件只增加两个观察测试。[原 gateway](fixture/boot_resident_gateway.rs.baseline)与[隔离 gateway](fixture/boot_resident_gateway.overlay.rs)及 Cargo 输入可复核；machine include 只链接原源码，不接 catalog binary，不生成另一份 production authority。

## 执行结果和配置纠正

既有10条命令使用 `sos-kernel --lib --features formal-c3,c4-memory-import`、`RUST_MIN_STACK=67108864`、单线程和初始不存在的专属 Cargo target。25项唯一 tests 全部通过：gateway15、预算2、lifecycle/resident/VM8，0failed、0ignored。Host fixture 不执行真实 HS data-plane、ecall、G-stage/all-hart fence 或整个 materializer composite。

三次隔离命令分别是：

1. 首次默认配置：`--no-default-features`、原 `/target` 缓存，RC0，两项观察通过、996filtered。参数没有遵循专属缓存/正式features要求；原记录保留，不投影为正式配置复验。
2. 正式配置首次：同一补丁，`formal-c3,c4-memory-import`、专属target、正式host栈，因overlay缺原machine源码include，编译RC101、stdout空，零test执行。不是断言失败，也不把它从13条实际命令中删去。
3. 原machine/profile源码链接补全后，相同正式参数复跑：RC0、两项观察通过、1092filtered。差异仅是隔离workspace可见的原include，主线源码不变。

共13条实际命令：12条成功、1条隔离配置编译失败；测试断言失败0、ignored0。成功 test 执行29次，唯一27项（25既有+2观察），同名观察在两种配置重跑不重复计唯一数量。两项观察断言当前 `WrongState`、无新 wire、BackingLive 保留；通过表示确认现状，不能写成修复通过。

派生摘要中4条overlay声明最初用了尚未存在的构想路径，现已改为实际保存的fixture/patch路径；原摘要保存在`test-summary.initial.json`，更正记录与前后SHA见`derived-metadata-correction.json`。原日志、声明行和执行结果未改，不是测试失败。

证据checker首次把两个diff算法产生的hunk文本直接比较，因相同闭括号的对齐选择不同而误报；初版checker/manifest与RC1日志保存在`verification/`。现按原unified patch在内存重建并核最终源码字节，未改原补丁。交付checker的C5措辞误报也保留初值和更正依据；两者不属于测试失败或apply状态变化。

第二次checker误要求隔离Cargo.lock与整仓完全相同；实际offline kernel-only workspace剪裁了无关包。`fixture/lock-subset.json`逐包核保留的version/source/checksum/dependencies全等，原仓lock未改。该次RC1/checker保存在`verification/second-*`；后续核真实子集，不把配置差异掩成同一文件或放松依赖身份核验。

第三次checker把摘要的`formal-c4-failed-compile`标签误作raw文件前缀；`verification/third-*`保留该次RC1与脚本，现显式映射到实际`formal-c4.*`原日志，摘要标签和原文件未改。

## 清理与边界

[cleanup.json](cleanup.json)记录专属target初始absent、清理前1192124KiB、隔离副本9700KiB，两个exact owned路径均删除且复核absent。首次误用的原target无运行前快照，新增缓存量未知，因此保留原target，不通过时间猜删缓存。原14个untracked目录和C4 fixture均保留。

本轮没有主线Rust/authority/wire修改、外部密钥读取、签名raw、ELF、QEMU、cross或实际硬件故障注入。production fatal影响来自实际调用链静态核对；观察实验仅在adapter fixture层。已发布页的闭包、普通VM/StartStack债务及C5 durable Audit/登录/shell、普通`/app`/`/deps`门分别沿原任务，不混入此提案。

`verify-evidence.py`只读验证manifest、Git来源、切片、补丁与实际test/declaration/metadata/清理，不构建、不修改、不签名。manifest包含本目录除自身外的所有证据，raw EOF空白诊断若有按交付检查精确保留，不能为通过diff检查修改原stdout。审计与提案的OpenSpec strict、links、scope及actual counts见delivery检查文件。
