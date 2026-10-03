## Context

原 CLI 在 `env::args_os` 中取得参数，UTF-8 转换成功后调用 `parse_store_id`。`str::len` 是字节长度；`value[start..start + 2]` 则要求两端都是字符边界。检查长度不足以建立这个条件。原库构建 API 不接受字符串，因此缺陷局限于 standalone formatter 的参数解析。

## Goals / Non-Goals

让所有非十六进制输入走现有结构化拒绝，保持32字节身份、合法大小写和 formatter 的非零身份检查。只完成该工具的最小闭环；不抽取共享 parser、不改变 CLI 参数集合，不处理镜像或设备的运行期状态。

## Decisions

1. 以 `as_bytes()` 上的64字节精确长度与 ASCII hex-nibble 校验解析32对。每个 byte 的合法性必须先成立；不以 panic 捕获替代校验，不对 `str` 做固定字节切片。
2. 继续返回 `Option<[u8; 32]>`，让原 `parse_arguments` 和 `main` 持有错误消息、usage 与退出2。合法全零输入仍进入原 formatter 的非零 store-id 门。
3. 测试覆盖至少一个切片终点落在三字节字符内部的64字节样本，并覆盖四字节、首字符、边界对齐双字节对照；与短值、非法 ASCII、大小写和32字节结果一起核对。真实 CLI 的失败须无输出。

## Risks / Trade-offs

相邻 digest parser 还要求非零值；直接复用整个函数会意外移动 store-id 的策略门。本项只借鉴字节解析方式，不统一两种输入策略。现状的三次 panic 是修复前观察，不得记成修复后通过。
