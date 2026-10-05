# B1 M1 slot/control v2 shared codec：局部收据

2026-10-05。本切片只完成 authority-free 的新代槽头、完整 source 校验与控制页
encode/parse/select。它使 v1 magic/version 与 v2 在字节层互拒，但不选择物理设备、
签发 machine policy、提交 InFlight 或授予 VM 启动权。

## 已核合同

- `m1_boot_slot` 严格解析 4096-byte `SOSSLOT2` header，沿固定 256-byte 字段布局
  核 version/flags/zero reserved、物理槽容量、非零 key/digest、source 长度和 checked
  槽内范围。`boot-auth` 用**调用方**提供的 `TrustedBootRoster` 严格验证 `[0,128)`
  的 Ed25519 签名；返回的 header 仍只是数据。payload 核验要求 header、机器传入的
  generation/slot capacity、source digest/topology/两个 workspace ID 及两份 local
  BootBundle canonical/序号全部匹配。
- `m1_boot_control` 用 `SOSBCTL2`/version 2 的原 4096-byte 布局编码 LastGood、
  Candidate、InFlight 的**同一完整 source identity**，严格校验 flags、reserved、
  CRC32C、commit marker、不同物理槽、attempt 与候选关系和唯一最高 record
  generation。encode/parse/select 都接收调用方给定的 exact 物理槽容量；每个存在的
  identity 都要满足 `4096 + source_bytes <= slot_capacity`，控制页的 CRC 不是认证。
- 最大 source 长度在 `m1_boot_source` 统一为
  `2 × MAX_BOOT_BUNDLE_BYTES + 8191`；三层共同拒绝不足 4096-byte source 或超格式/
  物理槽上限。没有 v1 fallback，也未把单 BootBundle 的 64 MiB 上限误用于完整双 VM
  source。control identity 的 bytes/digest 始终指向整个 source。

## 验证

实现代理在专属 target 通过 `m1_boot_slot::tests`：`boot-handoff` 2/2、`boot-auth`
3/3；target 清理 1.3 GiB。主代理在独立 `/tmp/scriptos-m1-v2-review` 下运行：

```text
CARGO_TARGET_DIR=/tmp/scriptos-m1-v2-review cargo test -p shared --lib --features boot-auth --offline --quiet
  273 passed, 0 failed
CARGO_TARGET_DIR=/tmp/scriptos-m1-v2-review cargo test -p shared --lib --features boot-handoff --offline --quiet
  265 passed, 0 failed
```

新增负例覆盖 v1 magic、错误长度/版本/保留位、超槽 identity、错误签名 key、source
tamper、错误 topology/workspace/sequence、control CRC/commit/flags 与 InFlight 错配。
`rustfmt --check` 对三个 M1 codec 文件和 `git diff --check` 通过。主代理专属 target
已清理 1263 文件、238.9 MiB，未动共享 `target/`。原
`bootstrap_preparation` dead-code warnings 仍存在。

源码 SHA-256：`m1_boot_source.rs`
`5ad445ddf7600507bd232956a836c344c846527956676ce489202cba9c0a2783`；
`m1_boot_slot.rs`
`18c9c584836842979fe05857dad1a0a6e7aea76e687adda0af0ec21626c1ae96`；
`m1_boot_control.rs`
`99e1e8acab85b4496d27390be3e727c61b8974205c11949b58a4b4e1ed7c4172`。

B1 2.2/2.3 仍开放。现有生产链仍签 C4 单 bundle v1 槽并以旧十一 root
健康解释启动；M1 machine manifest、真实 9/4 画像和 normal ELF、slot/control v2
签名 producer、HiveBase attempt/source lease、两 kernel 分阶段启动及资源/guest 验收
均未接线。此 codec 的同值结构不得作为来源真实性或运行权威。
