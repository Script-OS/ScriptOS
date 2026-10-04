# RawStore formatter CLI 的十六进制输入完整拒绝

## Why

宿主产物逐项审计 AP22 确认 P2：`provision-raw-store::parse_store_id` 先检查 UTF-8 字节长度为64，再以固定二字节边界切割 `str`。例如 `a€` 后接60个 `a` 共64字节，首个切片终点落在字符内部；原始 CLI 实际 panic，退出101，绕过既有 `Option` → 参数错误 → usage/退出2 的失败路径。

三种此类输入均已复现；短 ASCII、非法 ASCII 和边界对齐的双字节字符正常拒绝，合法 ASCII 已越过 store-id 解析。所有观察在解析阶段结束，没有创建镜像或读取密钥。这是宿主工具的输入处理缺陷，不是 guest、存储权限或签名链绕过。

## What Changes

仅修正原 `parse_store_id`：直接校验 ASCII 十六进制字节对，再写入32字节结果，所有不合法输入返回 `None`。复用当前大小写接受规则与错误出口；不增加新的共享 parser、格式、兼容分支或 CLI 模式。相邻 root/C3 digest parser 已采用字节对与 hex-nibble 校验，不需为本项改动。

已增加针对 UTF-8 边界、非法 ASCII、长度和大小写的回归；真实 CLI 的非法输入退出2、显示原错误与 usage，且没有产生最终或临时输出。验证记录见 `evidence/20261004-validation/results.json`。

## Capabilities

`skip_specs: true`；实现已经声明的 `64_HEX_DIGITS` 参数拒绝行为，不改变 RawStore v1.1、store-id 身份或 runtime authority。

## Impact

范围仅 `crates/packaging/src/bin/provision-raw-store.rs` 及必要的原工具回归。保持现有全零值由 formatter 的 `InvalidStoreId` 门拒绝，不在本项重定义身份策略。输出发布、几何、allocation tree、文件同步和 runtime mount 均保持各自契约。

依据见[宿主产物逐项审计](../poc-to-target-cutover/reviews/20261004-artifact-publication.md)、[RawStore v1.1 的 offline formatter 边界](../../../docs/interfaces/storage-formats/raw-store-v1.1.md)。不重建正式 raw image，不以 host CLI 修复代替 C5 登录、shell 或 `/app`、`/deps` 运行验收。
