# workspace 散帧与连续前缀保持一致

## Why

workspace 逐项审计 W18–W20 确认 P2：GuestContext 规定 region_size = prefix_size + extra_n×2MiB。已有散帧后邻区释放，ws_grow 仍调用 region_grow；后者只返回连续 HPA 前缀大小，ws_grow 却将其写成总大小，并从旧总 GPA 末尾建 identity mapping。散帧 metadata 与映射因而错位。

同源 host 模型：2MiB prefix + 1 散帧，再连续 grow 2MiB，成功回复总大小 4MiB、prefix 4MiB、散帧仍 1；应有的 6MiB 不变量已破坏。随后 shrink 成功回复 2MiB、prefix 仍 4MiB，并留下指向已释放、重新分配 HPA 的旧 GPA 映射。没有执行实际页表写入、TLB、guest 或跨域读写。见[逐项审计](../poc-to-target-cutover/reviews/20261003-workspace-focus-membership.md)。

## What Changes

在既有前缀/散帧表示下保持 append-only GPA 布局。已有散帧时继续追加散帧，不再扩展其前方的连续前缀；无散帧时才尝试连续扩容。grow/shrink 成功后总大小、prefix、extra 数量及各 GPA→HPA 一致，失败不留下部分布局修改。代码和当前源码宿主回归已实施；实际 guest 映射与回收验证仍待[启动镜像 HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md)修复后补齐，见[实施证据](evidence.md)。

## Capabilities

`skip_specs: true`。使用已有 GuestContext 布局与当前资源所有权不变量，不新增公共 memory 接口。

## Impact

修改 crates/hivebase/src/workspace.rs 的旧动态 grow/shrink 局部逻辑及回归。复用已有 allocator/MMU，不搬移现有散帧、不增加 compaction、allocator、journal 或 manager；正式 MM gateway/all-hart revoke 仍由原 MM 项目处理。
