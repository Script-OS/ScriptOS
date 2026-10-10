# MM pinned DMA request identity 逐项复审（2026-10-05）

`38ef6ab395ac395d05b168128d62708debd23ad2` 将 pinned DMA 受理纳入原 MM Process/request 序列。本轮按原四项 task、design 和 SystemMemory 合同核对 20 个检查点，没有确认新的实现缺陷。原声明在 MM admission、kernel 原 publication 回归及 Native MM 静态门的限定范围接受；不改生产代码或原 checkbox，不另建重叠 change。

[完整证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/dma-request-recheck-20261005/manifest.json)保存 Git 源码、合同、命令、原输出、实际 MM ELF 和栈深工件。MM 本地测试与 kernel 原夹具分别执行，没有声称已经运行完整 Endpoint → MM binary → op5 guest 或普通登录/shell/app-deps。

## 输入和独立执行

基线为 `a0a3c00e69b15dd8edf0e73c088069be354f4f15`：554 个 tracked text 路径和 11 个同提交既有 include_bytes 测试输入；正式 MM 构建另加入目标 JSON，共 566 个 repository 输入。四个修复 Rust 文件与 38ef6ab3 blobs 完全相同。Native unsafe 和 MM binary 的并行工作树改动没有混入。inventory 另冻结 32 份基线/修复提交源码与合同，区分修复自身八路径 diff 和后续整合基线。

| 独立执行 | 结果 |
|---|---|
| MM default `mm_registry` | 14/14，RC0。 |
| MM C4 `mm_registry` | 61/61，RC0，包含 anonymous 与 Release。 |
| kernel formal-c3+C4 原 production driver op5 夹具 | 1/1，RC0。 |
| 主回归合计 | 76 次执行、62 个唯一测试；三次 host 编译均 RC0。 |
| C4 原容量 test 带输出补验 | 另一次执行通过；registry 490,800 字节、anonymous journal 34,816 字节。此前成功 libtest 捕获隐藏了数值，本次只为保存实际 byte 证据重跑该项。整体共 77 次执行、62 个唯一测试。 |
| nightly-2026-07-20 Native C4 `scriptos-mm` | RC0；实际 ELF 677,792 字节。同 formal MM target/features/codegen，只构建 MM，并添加 locked/offline/JSON capture。 |
| 实际 MM ELF shape + 原 Native call-depth 门 | RC0；`OK _start 20656`，低于 131,072 字节；保存 symbols、stack sizes、objdump、graph、原 sort bounds 和 depth report。 |

## 20 项 task/spec 核对

| 项 | 原 task 与检查点 | 独立结论 |
|---|---|---|
| DP01 | 1.1；原幂等 key | 仍从 kernel-minted Receive 与 active import 解析完整 requester，绑定本代 BootRoot/Process/root/workspace 等事实；payload 只带 request/profile，不新增 caller 或 AddressSpace selector。 |
| DP02 | 1.1；原高水位 owner | 高水位保存在原 `MmAddressSpaceLayout`，request 非零且须严格高于新请求高水位；已有 exact DMA request 在新请求判断前恢复原 admission。 |
| DP03 | 1.1；bounded admission | 每 root 复用 `MAX_ROOT_IMAGE_MAPPINGS=8` 上限保存 requester/request/profile/published。没有复制 pin、Buffer、grant、virtual placement 或 resident/Preserve charge。 |
| DP04 | 1.1；终态与清理寿命 | DMA 事实不随 source Close、kernel terminal 或 token drop 清除；保持到 MM generation teardown。不同 root 各自保留高水位和 slots，不靠全局 request 表互相退休。 |
| DP05 | 1.2；DMA 在 op5 前受理 | adapter 先调用 prepare；拒绝路径直接形成 provider failure，尚未构造/调用 op5。受理成功才从 prepared token 取 Process、AS、request 和 profile 构造 descriptor。 |
| DP06 | 1.2；跨 device/bulk 已用 key | DMA 逐项查 Projecting/Reserved/ReleasePending、last release 与 retryable abort 的同 requester/request；较低未受理 key 由高水位拒绝，不能把 device reservation identity 转成 DMA pin。 |
| DP07 | 1.2；跨 anonymous key | DMA 同时查 anonymous 创建 request 和 Release request id。尚未判定 anonymous 原创建 operation 阻塞新 DMA；旧终态/恢复事实与高水位继续由原 anonymous owner 持有。 |
| DP08 | 1.2；DMA 同 key 字段漂移 | 已受理 request 若换 profile 返回 StaleRequest；相同 profile 恢复原 root/slot/admission。prepared token 的字段只读，adapter 不再使用未经受理的 request 参数拼 op5。 |
| DP09 | 1.2；pending exclusion | 新 admission 在 op5 前占 slot、推进 high-water、清原 retryable abort；pending DMA 阻止同 requester 更高的新 DMA/device/bulk/anonymous 请求。同 key 的 DMA replay 仍有独立恢复路径。 |
| DP10 | 1.2；未知结果/明确错误 | 没有以单次 status 猜测首次 pin 是否存在；typed error、timeout 或 transport fail 不回退已受理事实。StalePermit 映射 StaleRequest，也不开放新 request 重签。无效 profile 可能保持 pending 到 exact 成功或代退出，是原 design 已明确的有限 fail-closed 选择。 |
| DP11 | 1.2；成功提交 | op5 Success 后只将 exact admission 的 published 标记设 true；重验 root AS、requester、request/profile。kernel 仍提供实际 Buffer/范围，MM 不自造对象或 grant。 |
| DP12 | 1.2–1.3；same-profile consumption | 已 published profile 的另一 request 始终拒绝；source 关闭/回收不能让它回到首次发布。其它 profile 可占独立有限 slot，容量满时不推进 high-water。 |
| DP13 | 1.3；反向跨 operation 冲突 | device/bulk 新 admission、anonymous 新 admission 与 anonymous Release 都检查 DMA 已用 id/pending fact；同 id 拒绝，未决 DMA 的更高请求不越过。C4 fixture 的冲突 Release 未调用注入的 exchange。 |
| DP14 | 1.1–1.3；device Release 语义 | device Release 继续沿创建时同一 request/reservation、原 tombstone/Observe/ack 闭环恢复，没有强行改为新的 DMA request id，也没有擦除高水位或 DMA 消费事实。 |
| DP15 | 1.3；状态不变/无重复 charge | 新 MM 夹具观察 regions、operation id、runtime layout count、C4 memory_usage；DMA admission 不造成新 virtual reservation 或 charge。capacity/wrong requester 的拒绝先于受理 effect。 |
| DP16 | 1.3；等值恢复/不同 caller | pending token drop 后 exact token 可重新取得并提交；较高正常 device 成功后较旧 exact published DMA 仍恢复原事实。两个 authenticated roots 的同号请求互不冲突，错误 Process generation 拒绝。 |
| DP17 | 1.3–1.4；原 kernel authority 回归 | 原 production-shaped 三 root 夹具实际执行 op5、拒绝无余量/坏 profile/漂移，exact replay 在 handle 余量为零时仍返回原 source handle、对象和逐字 grant，不再调用 backing；Device Bind 与 post-Ready 状态也由该原夹具检查。它没有执行新的 MM binary adapter。 |
| DP18 | 1.4；容量证据 | 原 C4 size ceiling assertion 通过，带输出补验得到 registry/journal 490,800/34,816；这是 host struct/import 预算，不冒充实际 DMA 硬件或完整 boot 容量对账。新增 admission 固定八槽，无 profile 扩容。 |
| DP19 | 1.4；目标编译与栈深 | 固定源码 target-compile 新 adapter；从原 verifier 提取 Native ELF shape/depth 函数执行，保留实际 PC graph 和 Rust stack records。_start 为零帧 tail-entry，call-depth 20,656/131,072 通过；没有只转引实施方 Markdown 数值。 |
| DP20 | 1.4；治理与边界 | 原 change/umbrella 两 strict、owned links、archive SHA/独立读回和自有 Cargo 清理完成。无全 formal gate、11-root profile regeneration、签名、QEMU、实际 Endpoint 链或硬件 DMA；普通 D90、动态 DMA 和 C5 apply 不由本轮代签。 |

原四 task 对账：1.1 的 requester/high-water、terminal 和 device Release owner 核清；1.2 的先受理后 op5、双向 key 冲突与 ambiguous 保留成立；1.3 的失败/容量/字段漂移/不同 caller 和 exact 恢复在既有 host tests 中通过；1.4 的限定 MM 与原 kernel publication 回归、实际 Native build/stack 和文档门完成。没有把两组 host 测试写成 Endpoint→MM→op5 实际串接，也没有把本地 published 标记升级为 kernel pin authority。

## 工件和后续

MM ELF SHA-256：`2e73bcf92fbbe606f30f283ec1ddbeed63bb46ba569e4f820b27234be0c9c36c`。构建与静态门均 RC0；三个 host compile RC0，77 次执行/62 唯一；容量补验的原因和次数单独保留。原 checker/native sort bounds 直接来自固定源码，没有添加观察 patch 或新生产测试。

本轮仅清理自有 Cargo target、source/reading 副本及已归档 ELF 复制件。签名钥、既有工件、Native unsafe 修复与 M1 文档 WIP 保留。下一步继续复审 StartPermit terminal observation 寿命修复，再按原 task/spec 推进剩余启动和应用链路。
