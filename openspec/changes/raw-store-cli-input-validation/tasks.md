## 1. 原 formatter CLI 输入拒绝（PROPOSED；未实施）

- [ ] 1.1 在原 `parse_store_id` 内用 ASCII 字节对解析替代 UTF-8 `str` 定长切片，保留大小写、长度、返回型及原非零身份门。
- [ ] 1.2 增加必要的三/四字节边界、双字节对照、长度、非法 ASCII 与大小写回归，核对完整32字节结果。
- [ ] 1.3 运行原 CLI 负例，确认退出2、原错误/usage且无最终或临时输出；原 formatter 与原 CLI 测试通过。
- [ ] 1.4 核对 OpenSpec strict、diff 和证据，确认无 RawStore 格式、发布机制、authority 或 C5 状态变更。
