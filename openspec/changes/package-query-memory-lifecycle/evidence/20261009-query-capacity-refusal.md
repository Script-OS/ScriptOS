# 2.1：确定容量拒绝与共享 checker 的可失败分配

## 原 owner 与实现

原 DrivenHeapError 改为保存实际原因，ReadyFailed 的 error/exhaustion/step/phase 数字投影保持旧含义。PackageAllocator 仅在 Ready、query binding 已激活、唯一 MM stream idle、active heap 没有 backing change 时，接受 allocation Exhausted/BackingUnavailable 或原 CommitAnonymous 的确定 CapacityExceeded，返回 null。Commit 拒绝必须先经原规范 reply、Invocation Close 和 exact range/action abort。Reserve/Decommit/Release、未知效果、Close失败、progress limit、布局/身份/phase错配均不可恢复。

共享 Native checker 的13个 query 可达 Vec growth 先 try_reserve；Allocation 沿原 dynamic/load/ELF/profile 错误链到 WinnerRecordError::Capacity，格式 Capacity 不改变分类。原3个 outer Vec 已使用 try_reserve_exact。局部表沿原 Drop 释放，private staging、完整验证、末次 Ref、late Describe和最终无trap copy保持原语义。没有新 allocator/verifier/cache/MM stream/charge owner。

## 实际 host

| 原 suite | 通过 / 失败 / 忽略 |
|---|---|
| runtime-native host46 | 47 / 0 / 0 |
| services host46 | 341 / 0 / 0 |
| native_package_contents host46 | 6 / 0 / 0 |
| 合计 | 394 / 0 / 0 |

新增5个 driven-heap 组合使用原 NativeHeap、真实 mapped arena 和 canonical FakeMM：确定 Commit 容量拒绝后 Close/abort/idle及随后 allocation；本地 arena 拒绝不发 trap且 live payload不变；Reserve/Decommit 容量不是 allocation拒绝；unknown 保留原request且不能清绑定；Close失败保留 Commit custody。另一个 heap 边界证明 MM 已 Close但本地 range/action 不匹配时保持 backing quarantine，不能仅凭 MM idle 恢复。

原6个真实 signed Native内容fixture沿完整共享 checker 执行。各 fixture 实际 alloc/realloc 数为25、16、16、25、16、16，共114次逐次失败注入；每次得到原 Allocation、临时 live block归零，解除注入后原 checker成功。只覆盖这些实际 fixture 的增长事件，不代表任意输入或生产 GlobalAlloc包装器已执行。

原 host44/45各有1项新测试准备失败：误将 AbsoluteDeadline::new(ticks,clock_epoch) 参数顺序反转，Clock在目标分支前拒绝。保留实际失败日志、原二进制和634项源码快照；修正为(2000,1)后的host46通过。旧 shared target二进制已被46覆写，历史失败只按 retained原件身份记录。

Luna独立host读回和Root实际物理读回均通过。Root完整读取75项fixed inputs、三个历史/当前source snapshot共1902文件两遍，以及当前3个actual binary/3个retained副本；历史2个失败binary单独核，不改写旧receipt。host未执行scriptos的Package GlobalAlloc/receive wrapper。

## 当前 RV64 与原资源门

producer26原20个构建调用、17个制品，实际RC0，200.667580秒。634项source与host46一致，恰有12 Rust文件不同于producer24；source.bin SHA256为`c8cd473576947f7ff1eb8c9ae502dc6e78216f4fdd39532eaeaa3436b11968ce`。另一个Python排序checker不属于source634，按owned verification input独立固定。

Native13原SYSTEM9/NORMAL4全部通过。Package栈128080/130800，SYSTEM/NORMAL Assembler为29792/131072、29808/131072；kernel51最大236720/507904、bootstrap64272/65536、restore-prefix0、HS123552/131072。原restore-prefix仅SIZE16负控实际RC1。没有提高资源上限。

原producer25的20个构建调用和17个制品成功，但Native13在system-audit失败：原whole-file sort pin拒绝已变更native_dynamic源码。它不是完整producer PASS，没有观测到栈溢出。Root重审完整四模块delta、原表长及Rust sort递归源后，只更新dynamic/load/ELF/profile四个SHA；全部sort/key/重复/重叠拒绝、25/29 quicksort和4 pivot界限、Audit23/3、其余closure pins及unknown recursion/indirect拒绝未变。新checker SHA256为`6787ae501ad99f7e9fae9b7bef152fd73674e19555c25575acd2fff534932d33`；原门在26实际通过。

当前 NativePackage release fingerprints绑定package-linker/fat-LTO：object仅elf/read_core/unaligned，BLAKE3与ed25519-dalek无Cargo features，Curve25519仅digest且实际build output为serial/64-bit。host defaults/fast/precomputed单独记录。16个已选registry源完整SHA读回；query可达低层object borrowed slices、hash固定内部数组和签名固定表路径未发现显式heap增长。BLAKE3 Portable是目标/cfg源码推断；不代表第三方全API、所有malformed输入、密码学或运行审计。

## 保留与清理

Root完整保留原ELF、dep-info、generated includes、静态门、日志、68个实际host依赖和363个feature/build-output文件后，仅清理自有T25/T26。失败25独立保存FAIL，不改写或冒充26。26的68依赖共102250206字节，逐字匹配既有retained原件，0个额外库payload；T26清理1599364647字节/2713文件，protected输入稳定，清理后可用40016310272字节。host缓存保留；其他agent目录及R/target未清理。

归档与独立当前读回结果在封存后补入本节。12项新Rust源码和622项确切已提交源码引用构成当前634闭包，排序checker独立作为验证工具保留；历史失败快照保留完整索引及差异，不重复旧RAW磁盘、固件或库payload。

只关闭2.1源码/host/实际RV64静态实施。1.2b外层取消对新MM Start的原子准入、完整1.2、2.2真实Native当前query ResourceExhausted/Buffer不变/terminal/rollback/句柄和随后同provider服务、2.3 guest门及完整F1/M1保持OPEN。Ready前producer23同盘重启失败不由本片修复。

## 封存与独立读回

实际 Root seal RC0：单一 gzip 流54230946字节，SHA256 `f5e771ed5f4badc52dbad2db63ffd4fe27fb500f8bb6dd69bd4b1f3910ad903a`，分为41943040和12287906字节两段；1573个 unique regular members，tar 展开231546880字节。Root 与 Luna 完整重连、gzip EOF/CRC、全部成员路径/大小/SHA256/mode和原件两遍读回通过。634项源码由12项新 Rust payload与622项确切已提交成员引用组成，排序工具单独绑定；旧44/45和25失败均按原身份保留。

68个库绑定明确分为64个旧 committed member引用和4个新唯一 payload。sealed manifest 的旧字段 `host_library_reference_count=68` 表示总绑定数；纯引用数为64，以 references 中的分区为准。保留已封存 manifest/parts，不回写旧事实。20个外部 manifest/parts 完整核验，不重复固件或 RAW 磁盘。

独立 reviewer v85核源码/host/排序，v86核当前 producer26/原静态门/实际 Native features，v87核当前归档与有限2.1 tasks。Root 完整读取其 reader 并逐字核所有已报告 fixed inputs；v87实际物理读回RC0。reviewer 按其文件名过滤规则未单独读取两个 public pkcs8 metadata成员及两个库；Root 与 Luna 完整核全部1573成员和全部68库，分别保留自己的读回结果。完整报告、reader、Root物理记录、执行回执及封存前后 normative UTF-8原文写入同目录 verification sidecar；封存前四份原文同时保留在 archive 和独立 snapshot。

本提交只交付2.1源码、Host与当前RV64静态实施。1.2b、完整1.2、2.2、2.3、真实 query/恢复/同盘重启及完整F1/M1继续OPEN。
