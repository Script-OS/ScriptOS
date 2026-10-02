# 2026-10-03 post-repair evidence

本追加归档封存 C4 审计修复后的正常/故障与全部保留失败轮，旧 pre-repair 归档不变。

- 文件：`20261003-post-repair.tar.gz`，24543707 bytes。
- SHA-256：`3fe33d5d0cfd6fa2d8f74e940c9f0c74478090532a709e102158cd0e4d07f7dc`。
- 成员：1179；其中 1178 个原始证据成员及一个逐文件 SHA/长度清单。
- 根目录：`c4-audit-20261003/`；清单：`post-repair-archive-manifest.json`。
- 从实际新解包副本逐成员核对集合、长度和 SHA，全部通过。归档构建/验证脚本也在成员中。

包含最终 clean gate 原日志与产物身份、三方 ELF 加载段对照、独立类型构建、同链 consumer 新盘/重启与五份原 mount 比较、真实坏签名/活持久页损坏、五个 root/PM 故障、Read/Flush 前终端及完整 Audit 对账、host dual-exit/capacity 和 source patches、失败诊断、命令/RC/冻结 observer。历史 target 草案保持当时判断，不覆盖外部的[最终复核](../post-repair-acceptance.md)。

排除 raw、ELF/build/Cargo 缓存、pyc 与私钥；签名盘/ELF 的 SHA 绑定保留的本地冻结输入。唯一 `.der` 成员是已公开的 `machine-ed25519-public.der`；签名字节与 canonical 无用户 preparation 都是公开测试证据。未清理其他任务缓存或用户配置。
