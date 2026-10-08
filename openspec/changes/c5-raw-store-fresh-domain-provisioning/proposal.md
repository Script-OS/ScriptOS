# Fresh RawStore 多域 provisioning

F1 首个 machine-approved source 必须位于真实 SYSTEM assembler Raw domain。原 offline seed 路径仅支持一次 Open 后一个业务域。复用原 formatter、AtomicNewFile、ObjectPut 和 RefCAS，为新建镜像显式填写多个业务域，作为 F1 source consumer 的独立前置。

不新增 runtime operation、authority owner、已发布镜像修改或跨域 dedup；F1、普通启动与 M1 保持开放。
