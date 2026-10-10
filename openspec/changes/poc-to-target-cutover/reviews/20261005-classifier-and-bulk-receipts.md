# 分类器与 bulk 单次发布逐项复审（2026-10-05）

`4f2a15ae` 的限定分类与 baseline 投影在独立宿主复放中成立；`2844b1bb` 的 MM admission 与 kernel op6 单次发布在同源回归中成立。本轮按两个原 change 各四项 task 和相关 spec 核 24 个检查点，没有确认新的实现缺陷。修正分类器收据一处 stdout 说明，不新增重叠 change，不改生产源码或原 checkbox。

完整输入、命令、原输出、准备失败与归档验证器见[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/classifier-and-bulk-20261005/manifest.json)。这些结果不完成全 OS 审计、十一根 C4 guest、C5 登录、shell 或普通 `/app`、`/deps`。

## 输入与执行范围

bulk 测试使用 `c132847e1f0edf76521c1ccb5e2fcf6ce797c1ee` coherent 副本。四个修改源文件与 `2844b1bb` 相同；复用 554 个 tracked text 路径，随后补齐同一提交的 10 个测试 `include_bytes!` 输入和一个 C4 catalog，共 565 个路径。原生 ELF 仅为这些既有测试夹具，没有本轮新构建的 RV64 ELF。

分类器与 baseline 固定为 `4f2a15ae` commit blobs。历史/当前 eligible 输入来自原债务门 archive 的 156/453 文件，609 个输入按旧 census 重放，不使用后续工作树变化。扫描复核期间 HEAD 从 c132847e 前进到 38ef6ab3，固定输入没有变；新 DMA 提交未由本轮测试签收。

## 分类器：12 项检查

| 项 | 原 task/spec 与检查点 | 独立结果 |
|---|---|---|
| CS01 | 1.1；12 类 pattern/scope | 原 scan 范围和 12 类 pattern 保留；新增分类仅处理 PID/Message 与 raw HPA/GPA 两类，不跳过整个文件或目录。 |
| CS02 | 1.1、2.1；host token | `run.sh` 只移除六个已裁定宿主 child token；混合 `QEMU_PID` 与 `Message` 的行继续保留，真实 `VFS_PID` 保留。 |
| CS03 | 2.1；token 边界 | 独立夹具加入 `NOT_ECHO_PID` 后重新计数；不把所有含 ECHO_PID 子串的 guest token 豁免。awk 的本地 ASCII token 规则与当前已审定输入对账，不主张它是通用语义 parser。 |
| CS04 | 2.1；两条否定说明 | 固定路径和完整 source-line 等值才排除；改变一句说明后重新命中，邻近真实 Message/sender_pid 继续命中。 |
| CS05 | 2.1；两条合法私有 mapping 说明 | 固定路径/完整行排除，不跳过同文件真实 IMAGE_HPA/GPA 代码。清除说明命中不等于赋予 VU 裸地址 authority。 |
| CS06 | 1.1、2.2；历史投影 | 历史原 PID 812 排除 12 得 800；raw 610 保持 610。历史 default/details 均 RC0。 |
| CS07 | 2.2；当前投影 | 原冻结当前 PID 847→808，raw 626→624；default/details 均 RC1，分别超 baseline 8 和 14，没有借校准消除真实余债。 |
| CS08 | 2.2；baseline 单调 | PID 从父提交 819 下调为历史投影 800，raw 610 不变；没有把当前 808/624 设为阈值。其余类别不变。 |
| CS09 | 2.2；正反 fixture/expect-zero | 正常 default/details RC0；expect-zero RC1，保留四 PID/两 raw 真例；变更 exact 文句和 token 后对应行恢复观察。 |
| CS10 | 2.1–2.2；rg/awk 错误传播 | 两类注入均 RC2、诊断保留。rg 外层 stdout 为空；awk 外层 112 bytes 仅含之前的 legacy_syscall 行，失败类别的部分输出没有被签收。parse/classification 失败同样以非零关闭门。 |
| CS11 | 2.3；收据措辞修正 | 原收据“两个失败都无 stdout”与其原 capture 冲突；现已限定修正为 rg 空、awk 留前一成功类别。原 captures 不改。没有把合法先前输出误判成整体假成功。 |
| CS12 | 2.3；实际次数/范围 | 10 次 checker 执行：4 replay、6 fixture，均保留 argv/UTC/RC/原输出/hash。另有两次准备/显示错误，分别 RC1 与未捕获 RC，均非 checker 执行。未跑本轮全 formal gate、Cargo 或 guest 来验证分类器。 |

原 task 对账：1.1 完整输入与职责分类通过；2.1 窄规则及混合真例成立；2.2 同一规则下历史/当前投影、下调 baseline 和拒绝余债成立；2.3 strict、限定收据修正和 archive 读回完成。4/4 原实施声明仅在此范围接受。

## bulk：12 项检查

| 项 | 原 task/spec 与检查点 | 独立结果 |
|---|---|---|
| BP01 | 1.1；契约定位 | Memory Service 的 SystemMemory §“一个 profile 只铸造一个 Buffer”与原 generation/owner/profile 契约一致；本项没有反写成“每 request 一个”。 |
| BP02 | 1.1；MM 事实保存点 | 同 registry generation 的 Projecting/Reserved/ReleasePending 保存 requester/profile；成功 bulk Reserved 没有 device release 路径，事实持续到 registry teardown。 |
| BP03 | 1.2；MM 拒绝顺序 | exact requester/request 恢复先行；另一 request 的同 profile 检查在新 placement、operation id、high-water 和 C4 charge 前返回 StaleRequest。额度不足不再承担唯一性判断。 |
| BP04 | 1.1–1.3；确定失败回滚 | Projecting abort 释放 region、恢复前一 high-water 并保留 exact retryable_abort；原 key 能重试，未成功发布不会永久消费 profile。其他请求序号命名域由原独立项持有。 |
| BP05 | 1.1–1.2；kernel journal/独立门 | 原 MemoryControlBulkProfileBinding 新增 generation-local published_request_id，首次成功后固定；owner/root/profile 由 canonical sealed journal 查得，MM 私有投影不是 kernel authority。 |
| BP06 | 1.2；op6 新 request | sealed profile 若已记录另一 request，前置返回 StalePermit；不会新建 provider view、Buffer、source handle 或滚动 deadline。 |
| BP07 | 1.2–1.3；等值恢复 | 相同 request 必须同时有 journal 标记和原 live Buffer；逐项验证 binding、provider view、唯一 source handle、rights/deadline/budget/delegation 与 revocation，返回原对象/handle/grant。 |
| BP08 | 1.1–1.3；Close/terminal/回收寿命 | caller-owned terminal 后另一 request 仍拒绝；source Close/Buffer 回收不会清 journal。live lookup 空且 journal 已消费时原 request 也拒绝，不把对象缺失当首次发布。 |
| BP09 | 1.1–1.2；首个 effect 与唯一写点 | 全部 fallible preflight 后提交 provider view、Buffer、MM handle，最后在同 mutation gate 写该 profile request。stage 只在 Minted 接受 canonical 唯一 key；Active 不可重装 profile。D90 exact retirement 才擦除 profile 前缀。 |
| BP10 | 1.3；有余量/不同 profile 控制 | MM 在 Projecting/Reserved 后有额度余量时重复拒绝，region/high-water/op id/charge 不变，原 key 恢复；另一 owner/profile 可独立 Project 后 abort。kernel 夹具有 Buffer/handle 余量仍拒绝第二 request。没有把“另一个 profile 完成真实 guest Buffer 发布”写成已验。 |
| BP11 | 1.3–1.4；实际 host 回归 | MM 默认 11/11、C4 12/12；MemoryControl 22/22；bulk 与 DMA production-shape 默认/C4 各 1/1。共 49 次执行、36 个唯一名字，没有新观察 patch 或新增生产测试。夹具含三 root，并非十一根实际 Endpoint 链。 |
| BP12 | 1.4；policy/预算/ELF/门 | policy digest 仍只覆盖 sealed policy，不包含消费状态；无 wire、quota、instance-limit 或 profile 扩容。实施收据的 C4 formal build、_start 63,184/65,536、51 S1 root、op6 frame 7,184（旧 7,168）只作转引，本轮未重算其 ELF/硬件效果。 |

原 task 对账：1.1 owner/generation 与 Close/retire 保存点静态成立；1.2 MM/kernel 双门在同源 host 回归成立；1.3 既有恢复、余量拒绝、Close 和失败控制实际通过，不同 profile 的实际证据为 MM 独立选址；1.4 本轮 host 和 strict 完成，正式 ELF 数字来自实施收据，十一根 guest 与 C5 apply 保持原门。原 4/4 声明不升级成更大范围验收。

## 构建失败、归档与后续

六次 Cargo 编译 RC 为 101、0、101、0、0、0。首次 MM default 漏了 10 个既有 include_bytes 输入；C4 再漏同提交的 `qemu-virt-m1-catalog.bin`。补齐原 blobs 后完成，保留全部原日志与输入 hash；已经通过的默认 11 项没有重复执行。两次都是审计副本输入不足，不是主线产品编译缺陷。

分类器准备阶段曾用错 zip member 名而 KeyError，另一次输出展示 shell token 错误；原失败信息和 RC 缺失如实保留，不计入 10 次 checker 执行。HEAD 漂移与冻结 commit 输入区分，不用新 DMA/VM 变化冒充本轮回归。

执行分类器、bulk 与 umbrella 三个 OpenSpec strict；验证所有 archive member SHA-256、565 个 bulk 输入、49/36 host、6 次编译、609 旧扫描输入引用与 10 次 checker 收据。清理仅删除本轮自有 Cargo/source 副本和已由 runner 清理的临时扫描夹具，保留签名钥、既有正式工件与他人 WIP。

下一步继续复审独立修复和剩余 task/spec。原 VM root-binding follow-up、DMA 请求身份修复与普通登录/shell/app-deps 链路由各自 owner 保持，不能据本轮通过跳过它们。
