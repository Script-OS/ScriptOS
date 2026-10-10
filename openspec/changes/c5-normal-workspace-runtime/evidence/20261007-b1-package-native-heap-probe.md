# B1 Package 原 NativeHeap 的有限 verifier 测量

## 关闭范围

基于 `2d48448f418f4d96e19e45a7f6b3b7fda841ef62`，关闭原开放 `2.3-resource-startup` 下的有限 consumer 测量子项。原 service/allocator/verifier 产品实现、资源上限和两个必要下界 helper 均未修改。新增测试接入原 `bootstrap_heap::allocate_layout_reporting`、`runtime_native::heap::NativeHeap` 与 `mem::Heap`，验证内部 Vec/parser 临时分配不能被已有的三块显式缓冲区下界覆盖。

本片不是完整资源 freeze。当前两 winner 的正式 fixture Catalog、最大已批准输入、实际 RV64 Entry/Ready、MM Installed/退款、Assembler 生命周期与 9/4 workspace/physical 联合峰值继续原总项。

## 输入与执行路径

- Frozen `source-final-v6` 和 `source-causal-v6` 各658输入，包含657个原 tracked 编译输入和新增 host test module；每次实际 build/run 前后核 bytes/SHA-256。
- 复用原 `native_record`、`fixture_policy_preimage`、`Storage` 与原 Raw fake。它们使用当前 ABI13 consumer 真实制品及签名，不新增信任 key。这里的单 winner Catalog 是原 helper 编码的146B有限输入，不能称完整当前268B Catalog或生产 provisioning 批准。
- 先在 host allocator 准备 record/storage/Raw 脚本，再启用当前线程 Native allocator：Catalog分配 → 非空 Published journal恢复 → Catalog绑定 → 最大 record156000B与mapping65536B同时存活 → 历史完整性验证 → 当前信任 winner/native_profile验证 → scratch dealloc → Catalog保留 → 测试末尾释放Catalog。
- `verify_history_records_with` 的 `current_trust=None` 只流式历史完整性。当前 winner 的 `Some` 路径才保留 object内容、borrowed objects和native parser的临时Vec；测量没有用history成功替代当前验证。
- Raw fake的Pause只在每次I/O callback内部；MM fake的Pause只在原 frontend trap callback内部。两者排除脚本记账的host Vec，真实verifier临时分配仍走NativeHeap。Native allocation失败返回null，不走System成功fallback。
- cfg(test)、C4 feature且非ScriptOS target才编译全局allocator。TLS只影响本测试线程，未启用scope的其他测试仍走System。State持有真实独占借用，Guard把其生命周期限定到同步callback；unsafe scope只允许Copy统计值退出，禁止捕获、泄漏或跨线程带出Native指针。

当前fixture输入：

| 原输入 | 字节 | SHA-256 |
|---|---:|---|
| consumer.manifest | 1656 | f98f420a65d6a3f221b570014d900cdd6c05299486be8c3056033872e9c247d5 |
| consumer.elf | 20288 | b9a96354a88ff7a0631e4dc0eca1b3b10a4cf0ebf87eb2e5564bae16f97c664e |
| answer.contract | 535 | 566f4200607385c97ac90e0c364d3db0cccfb0924af0d378eb7727cb5ce2966a |
| consumer.entry-contract | 192 | a941bd9469417e854727f53fc544fe47bbad7df1f180abfde3cea963773f2e4e |
| consumer.provenance | 512 | 92d83f1ee03707ce462a584cac1238f6c70fae0480a2f235a0b0872970df8598 |

## 实际测量

stable和项目固定nightly的最终exact probe得到完全相同的统计值。统计在heap仍Active时复制；每次allocation完成后采样confirmed backing high-water。本成功脚本只有Reserve/Commit，没有Decommit/Release，所以backing单调，采样覆盖其最高值。

| 阶段 | live blocks | requested当前 | requested峰值 | allocated当前 | allocated峰值 | confirmed backing/峰值 | Native allocations |
|---|---:|---:|---:|---:|---:|---:|---:|
| 三块显式缓冲 | 3 | 221682 | 221682 | 262336 | 262336 | 327680 | 3 |
| 历史完整性完成 | 3 | 221682 | 221682 | 262336 | 262336 | 327680 | 3 |
| 当前winner完成 | 3 | 221682 | 244385 | 262336 | 289600 | 983040 | 33 |
| scratch已dealloc，Catalog保留 | 1 | 146 | 244385 | 192 | 289600 | 983040 | 33 |
| 测试末尾Catalog已dealloc | 0 | 0 | 244385 | 0 | 289600 | 983040 | 33 |

所有allocation failure为0。原32×64KiB arena发送512个4KiB payload页Reserve；MM fake记录的Commit ranges总量与confirmed backing相等。327680B是5个allocator页/80个MM页；983040B是15个allocator页/240个MM页。

`requested`是请求字节，`allocated`是class/large capacity，均不能除以页大小替代backing峰值。临时对象释放后，原mem empty-retained sizeclass仍持有committed backing；dealloc没有隐式Decommit。最后一行没有执行Release，不能把live=0解释为MM charge或物理页已退款。原生命周期控制另核Decommit/Release与unknown/close失败；本测量不代替它们。

## 控制与异常路径

| 最终实际执行 | 结果 |
|---|---|
| final-stable-v6 exact probe | 1 pass，RC0 |
| final-nightly-v6 exact probe | 1 pass，RC0 |
| 两工具链Native panic payload及同线程复入专控 | 各1 pass，RC0 |
| 两工具链原service lib | 各268 pass/0 fail/0 ignored，RC0 |
| causal-nightly-v6 compile | RC0，实际test artifact fresh=false |
| causal-nightly-v6 exact probe | RC101，断言Native allocations `3 != 33` |
| 原runtime-nightly heap::tests:: | 8 pass/0 fail，RC0 |

单因子causal只在原Raw测试的当前winner验证外加Pause及drop；三块Native缓冲、history、真实验证输入和返回结果不变。真实verifier成功后，Native临时分配消失，原测量断言拒绝该host绕过。658输入只有这一源文件不同；最终Copy测量断言在scope退出后执行。

早期causal-v2/v3已经触发3!=33，但返回SIGABRT(-6)，未计为正常RC101。它暴露测试panic/unwind运行时分配穿过allocator scope的风险。最终scope同步catch，先在Native context内销毁原payload，再核零live/failure并reset；违反unsafe scope合同则abort，禁止把Native指针送给System。panicking时的host运行时分配走System，dealloc始终按原指针来源。独立专控把真实Native-backed Box作为panic_any payload，外层catch核reset后生成的精确System新panic；随后同线程再次进入scope，真实分配/释放一块，核1allocation/0live/1页commit，均RC0。早期诊断与制品保留在归档，不覆盖失败历史。

原runtime8项包含7项frontend/生命周期及1项control storage：真实Reserve/按需Commit/显式Decommit/Release、layout capacity、unsupported layout、unknown Decommit同request/quarantine、definitive rejection与close失败不退款、commit拒绝/无关范围、超过MM journal容量复用原有pending record。其binary编于source-final-v1；runtime-native/mem/shared及依赖输入与最终v6逐字节一致，变化只在system-services测试源。它们仍是host typed fake控制，不是实际MM物理scrub/Installed证明。

## 工具链与实际可执行文件

stable `rustc 1.98.1 (48a229cea 2026-09-01)`；项目固定 `nightly-2026-07-20` 为 `1.99.0-nightly (9f36de775 2026-07-19)`。保存原rustc -Vv/cargo -V输出。两次都是aarch64-apple-darwin host/debug；固定nightly与既有Native producer相同，但并未在RV64运行。Rust Vec增长/目标layout不是ABI承诺，数值只绑定此次固定输入和host工具链。

| 保全实际binary | 字节 | SHA-256 |
|---|---:|---|
| final-stable-v6 service lib test | 14535400 | 31d19074f9e70f57ae3639ec5f15262bf2c91daad8be3d3393f5b1eaf20a8430 |
| final-nightly-v6 service lib test | 14535928 | 5ebd417f2818d2b59dbea508d3a8c6159c32e26a0146b2a28b74b406604d1667 |
| causal-nightly-v6 service lib test | 14536152 | 861d7e71f2be9896299744bf1e308b9836aaa65bd93eabe802abe998a296b0f8 |
| runtime-nightly lib test | 2302320 | 4dc1fbfa702321550d2560ea5f491e69d8198fa75e05a8b75dc0eab84a689b73 |

全部原Cargo stdout/stderr、actual executable路径/bytes/SHA/fresh flag、build/run参数、source manifests、编译脚本及早期diagnostics保全。锁定offline依赖与原Cargo .d/fingerprint metadata共同记录编译来源；不是完整hermetic process-read trace。最终五项Rust测试源与live owned字节全等。

## 原资源总项后续

原MM对512页Package payload arena加两guard计514 Virtual，Assembler48页payload计50 Virtual；必要helper的payload512/48不是完整provider debit，原`2.3-resource-startup`已补这一核对条件。confirmed backing不是实际Installed resident，也不覆盖Unknown Commit可能已计费的情况。

若机械地在旧SYSTEM9必要下界2018 Resident里将80页换成此次host240页，可得2178页，超过原2048。但这只是待验证的假设场景：MM107退款、Assembler恢复的时间关系及实际target commitment均未联合证明，不能称正式九根峰值或据此提高fixture预算。原helper的最低接受只能说明必要下界，30页余量不能证明完整启动。

后续沿唯一provisioning及实际9/4制品核完整Catalog/批准最大形状、原MM close/fence/scrub/recycle、Assembler Ready前Decommit/Release、物理Installed和ordinary余量。2.2/2.3/2.5及guest继续开放。

## 归档、独立review与清理

独立review NoCargo重跑最终v6：pinned-nightly exact probe RC0/1pass、Native panic payload及同线程复入 RC0/1pass、single-factor causal RC101/1fail，无SIGABRT。两树各658输入前后相同，actual binary身份不变。最终receipt4851B，SHA-256 `84f416f53d819bb5955a745b3435dbbc8b99ea4bab2e789127512be9b42cbc47`；原runtime8依赖源与v6全匹配。review接受本有限测量，完整资源总项保持开放。

清理仅删除 `/tmp/scriptos-b1-package-heap-measurement-target-20261007`：1003文件、433970897逻辑字节（约414MiB），target已不存在。删除前核归档所有payload与E/T inode无交集；删除后原归档payload全未改变。其他任务的repo target与文档WIP未清理。before-cleanup archive17232580B，SHA-256 `53d59c03e8b8d25daa2b199711204db4c427e32a1702502555a0cdffd0846db3`；最终归档进一步包含cleanup receipt。

最终[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-package-native-heap-probe.tar.xz)17233032B，SHA-256 `5b36fd94930708a19d0b11d3de1145d79abd5786af544d530102dd91e9b3c1d9`；9305 payload，1444 regular、7861内部hardlink，全部逐项核bytes/hash且无外部链接。index SHA-256 `e1d30fba0a5474d9da676d2dff478b26c841c00525190b8f239822e5beba2aa3`。OpenSpec strict、五项Rust rustfmt与diff check通过；只提交五项Rust测试源、原tasks、本证据及归档。
