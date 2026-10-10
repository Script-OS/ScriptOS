## 有限 caller 修复

- [x] 1.1 核对完整 caller、唯一 request 1 调用点、原 retry helper、source-window contract、Take/cancel/reap/close，固定原身份、次数与错误分类。
- [x] 1.2 将 checked absolute deadline 移至 retry closure 外，保持相同 epoch/end 与原请求；不扩大上限、不增加 helper 或字段。
- [x] 1.3 留存完整源码差分与 reviewer v182 源码复核、三个既有 retry 控制、当前 linked Native Entropy 及原 Entry/ABI/栈深门；保留失败迭代和完整 compiler payload，清理专属 target。

本 change 只接受上述有限修复。Guest strict restart、Entropy CryptoReady、无熵 consumer、C5 2.1h 与 M1 不在这些勾选的含义中。实际层次、失败及磁盘清理见 [evidence.md](evidence.md)。
