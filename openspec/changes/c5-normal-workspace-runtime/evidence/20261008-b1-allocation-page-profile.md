# B1 allocator page profile

父提交：`5fb57ba725306a54b807a8650bbbc20e2afa395c`。本片关闭原 `2.3-resource-startup` 下的有限子项 `2.3-package-allocation-page-profile`。最大批准输入、实际 MM Installed/物理联合 freeze、普通应用容量和 guest 继续原总项，完整 2.2/2.3/2.5 与 M1 保持开放。

## 架构与修改

原空 backing 回收已闭合，但当前两 winner 验证峰值的所有 allocator 页都有 live block，不能靠再次 trim 退款。私有 trace 记录原完整53次 allocation/53次 free；每个事件以独立 live Layout/offset shadow 核对 requested、allocated、confirmed page union。旧峰983040B（240个4KiB MM页）来自三个显式大分配和同时存活的多个不同class。

只将 `mem::PAGE` 从64KiB改为32KiB。原23个16..32768 class、64页/u64 bitmap和原Heap状态机保持；32KiB是同时容纳最大class、原Package2MiB arena和64描述符的最小二次幂。4/16KiB需要另改class/descriptor模型，未混入本片。

Package arena仍2MiB、原MM Reserve alignment_log2仍16（64KiB）、MM Commit仍4KiB。legacy bump仍1MiB+128KiB、现36个allocator页。Assembler原154660B完整准备缓冲区由3×64KiB变5×32KiB，必要下界48→40个MM页。source encoder 原helper自动沿PAGE计算，生产接受逻辑没有另加折扣；原static-only、精确最低、每维少1和最大Catalog拒绝保留。只更新测试中的profile数值。

`MAX_CLASS == PAGE` 的单槽边界用两个PAGE对齐的small allocation填满两页、第三次OOM且账不变、释放后复用连续large range验收。原remote collection控制仍有64个slot、两次32项批次。NativeHeap测试arena继续满足原64KiB MM对齐，测试页数由实际需求派生。

单个Heap最大容量由4MiB变2MiB。普通应用和多个arena管理另记开放 `2.3-heap-arena-capacity`；当前Package输入成功不替代该验收。

## 原输入的实际测量

私有trace和无trace控制都实际运行原Package verifier/NativeHeap/frontend，脚本MM transport不是实际Installed。原268B机器Catalog、完整两key policy、31MiB Normal image→RecoverOpen→remount→Ref/Object reader以及全部winner records/业务结果保持。两个profile各106事件、53次分配；原146B/非空历史控制仍独立保留。

| 当前两winner测量 | 64KiB profile | 32KiB profile |
| --- | ---: | ---: |
| requested peak B | 244507 | 244507 |
| allocated peak B | 289792 | 257024 |
| confirmed历史峰（4KiB MM页） | 240 | 144 |
| winner验证后，scratch仍live | 80 | 64 |
| 两scratch释放，catalog live | 16 | 8 |
| 最后catalog释放 | 0 | 0 |

原H2 2000步、seed和每步命令字段draw保持；独立private workspace按相同字节容量对照，原payload/不重叠/requested-capacity shadow和OOM无副作用断言均通过。

| arena字节容量 | 旧/新allocator页数 | 旧/新成功 | 旧/新OOM |
| --- | ---: | ---: | ---: |
| 262144 | 4 / 8 | 825 / 905 | 269 / 189 |
| 2097152 | 32 / 64 | 1094 / 1094 | 0 / 0 |

两MiB下requested peak227048B、allocated peak278368B、waste peak51320B及最大内部比例0.2708全等。256KiB下不同OOM改变存活集合，不把两个profile的requested峰差异说成同一live payload。host Page control大小9304→4696B；Heap912B。时延只保留日志，不用一次host计时声称性能门通过。

## 正式测试与实际工件

Cargo均串行、offline/locked、固定nightly-2026-07-20、jobs2/incremental0。最终host-v4五库：mem15、packaging193（21 ignored）、runtime-native35、system-services272、sos-services28，共543 passed/0 failed。mem integration heap_baseline3、heap_corruption7、heap_tests15，共25/0。最终host-v4、实际Native构建和candidate626输入一致，R的原lock保持。

原完整M1 producer实际新执行20 calls，全部RC0（139.032s）；九/四root、两kernel、完整Manifest/source/signed image/HiveBase ELF和request/receipt保留。source6758592B，SHA256 `9721b710ea1c92f3014e461e169b1ce28b40fa96b31c30e3c7e51f7c40c0127c`。这是offline producer，不是runtime admission。

独立LE parser81/0：SYSTEM静态V/P/R1909/1606/1891，NORMAL666/587/658；workspace ceilings仍4096/2048/2048。Package181/112/179、实际PT_LOAD BSS307216B；两Assembler各mapped389120B。匹配ELF字节不证明两部署共享物理页。

原13部署/10 distinct ELF+limit Native栈门全部RC0：Package115568/131072B，两Assembler28736/262144B，Raw65296/524288B。原HS closed graph+assembly合同123552/131072B通过，没有提高栈上限。kernel静态子集结果和普通terminal memcpy原失败单独保留，不声称whole formal ABI通过；copy回归按独立子项处理。

原MM import107额外transport只有close/fence/scrub/recycle后回到semantic baseline，不能从1891重复扣除。若假设这些退款已完整闭合、当前host峰对应实际Installed，条件算术1891+144=2035，仅余13个resident页；Ready后8加Assembler40为1939、余109。两式均未证明实际物理冻结、最大批准输入、同时存活峰或ordinary app余量。

## 失败保全与交付范围

E为 `/tmp/scriptos-b1-m1-page-profile-evidence-20261008`，保留baseline/candidate626、私有完整源码和symlink目标描述、实际producer工件、原栈门、完整控制日志和selected真实编译产物。外部私钥不进入包。

私有host-trace-v1因lock/workspace布置在Rustc前失败；一次offline generate-lockfile选了新registry版本，立即拒绝，随后从原lock通过metadata裁剪为原49tuple子集，零version/source/checksum漂移。该错误锁和日志原样保留。私有PAGE32-v1输出完整事件但旧allocated断言失败，v2仅校正测量断言后通过。

正式host-v1失败于旧Assembler下界；v2四项失败是旧16 MM页断言和不足154660B准备缓冲的测试arena；修复派生测试值，v3/v4均通过。H2-v1两standalone workspace共享target，PAGE32误复用旧executable，RC0且源码稳定仍不能作为PAGE32证据；两个全新独立target的v2均实际编译并输出4/32与8/64页。所有原attempt与receipt保持，不覆盖失败。

候选冻结、独立review、实际tar成员bytes/SHA256/mode读回及四个本轮owned Cargo target清理将记入固定交付补充。同目录证据包为 `20261008-b1-allocation-page-profile.tar.xz`；清理必须晚于真实归档成员核验，他人的WIP、target和旧固定证据保留。

### 固定交付补充

候选F为1174760B，SHA256 `fa6e7289154b9759cd573c171427d4bb03c73efc626cc642e7cf5661f856fd95`；2600文件/430075963逻辑B/397目录mode、owned15/source626/foreign9/index固定。独立全F读回零差异，Root候选47/0、actual独立46/0、历史PAGE32 trace35/0；独立重算10 Native图/13部署和原HS图/assembly均匹配。仅profile/current finite input PASS/STOP，普通terminal copy失败、最大输入、资源总项与guest不关闭。

STOP后只加入review leaf、其descriptor绑定的外部readbacks、F和归档helper。archive为32805848B，SHA256 `c780f1874defd9831189cc64f9789cf7f0ed3caaa87959350d4a5853ad4e7516`；2624 payload/434830429逻辑B加manifest，共2625实际成员，hardlinks0。每个成员stream读取bytes/SHA256/mode全等，原2600文件原样保留。manifest543393B，SHA256 `7456229f9e917a5ed079f3337ddcd04bcdf5c841b5d4dee53888cbd080466079`。包中候选MD固定，本段仅是包外交付补充；原目录mode保存在F，tar没有用目录成员声称解包目录mode验收。

真实成员核验后，再核本轮四owned target inventory及selected actual编译witnesses，删除trace604、host877、Native2470、H266文件，共4017文件/2193277268逻辑B；四目录均不存在。他人WIP、target、旧证据保持。外部receipt为 `/tmp/scriptos-b1-m1-page-profile-final-archive-20261008.json`。exact16路径单独提交和push由外部commit/push receipt绑定，避免文档自引用。
