# Boot ELF 在分配 page template 前完成有界准入

## Why

Boot ELF 审计 E16 确认 P2：共同模板算法先按 `p_memsz` 分配整段 Vec 并加入 image，root/kernel producer 随后才检查 mapping 数量，shared plan decoder 最后才拒绝超过64MiB的单 mapping。12KiB 的实际 ELF 样本最终返回 InvalidMapping，但 allocator 已收到67,117,056 bytes的单次请求；7个 LOAD 加 startup/stack 超过 root 的8项上限，也在返回 InvalidPolicy 前生成全部页。

这不是签名或 runtime authority 绕过：错误工件最终未输出。问题是已知不可能准入的输入先消耗大块宿主资源，更大 `p_memsz` 还可能使 infallible Vec allocation 中止进程。该项现已在共同模板和 root/kernel producer 内实施，验证边界见[evidence/results.md](evidence/results.md)。原始观察见[逐项审计](../poc-to-target-cutover/reviews/20261003-boot-elf.md)。

## What Changes

在共同 parser 与现有两种 producer 内，先以 checked arithmetic 验证全部 LOAD 几何、按各 policy 预留的最终 mapping 数量、单 mapping 与规范化 source 总量上限，再分配输出并 copy/zero。Root startup page 计入 image 上限；kernel 的 stack/page-table 与 root stack 计入各自既有 mapping 规则。最终 decoder 回读仍保留。

## Capabilities

`skip_specs: true`。兑现现有 bounded producer/schema 规则，不新增加载协议或另一份长期 LoadPlan。

## Impact

仅原 host producer 的验证/分配顺序与限定回归；不升 ABI、修改 page template 内容或现有合法 artifact identity，不扩大 BootService 集合，不开放 C5 apply。64MiB 是现有 bundle/object 的必要上限，完整 bundle 仍由其 owner 核最终 envelope 总量。
