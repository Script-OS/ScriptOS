# 后续 ec11/c703 独立补审收据

范围见[原报告补审小节](../../../20261005-b1-slot-control-review.md#后续-ec11c703-独立补审)，另固定 `c7033f8560fdfcb5551cf22c72c7ccb678f586b8`，没有改写原 `2e3` 验收。

[inputs-and-results.tar.gz](inputs-and-results.tar.gz) 为增量证据包：49 members、987,597 logical bytes，压缩 243,022 bytes；SHA-256 `bf4627b2bf3c94207bb23056e3a2211176c525c5f421f81d30d6dcd13b6d5f13`。逐成员清单见[manifest.json](manifest.json)，独立核对见[report-qa.json](report-qa.json)。

复现需同时使用[上级已提交基线包](../inputs-and-results.tar.gz)，outer SHA `5c4dbcd4008e288b676ecbc1de6fbb765a933f0e2eef9c1d4eb5edfb924e0783`。从基线包取 `host/source.tar.gz`（SHA `271470c4dd475aa069c37ad12e5f37cdc3dbdbf602b1bc6df4ce322e88d15a72`），在空目录按原模式解包，再以本包 `host/c703-delta/c703/` 的两份 exact Git 文件替换对应路径。`host/c703-input-manifest.json` 核全部 636 输入；634 项不变，原锁及运行前后源码全部一致。本包引用该已保全基线，不重复包含完整源码 tar。

本次实际 `--locked --offline`：shared boot-handoff `m1_boot_control` 6 passed/259 filtered；packaging `m1_boot_source` 4/136。命令、RC、字节/SHA、list、tree/版本和具体函数断言组见 `host/`。四份被修改的 header 是 identity bool 对照负例，没有重新验签；不是额外的签名拒绝测试。不同版本的重跑及内部 assert 不加算为前轮的新唯一测试。

`host/production-reference-search.json` 对照固定输入的全部 414 份 crates Rust 文件，实际命名引用只在 shared 定义/测试和 packaging 测试出现；此为词法证据，Atlas 空 incoming 仅限 focus closure。HiveBase/kernel 仍用旧 v1 authority。

五份 spec/task/实施日志 snapshot 和两份 patch 按 `git-inputs.json` 与 fixed Git 核对。没有 fresh gate、完整 suite/formal/cross/ELF、raw 签名、QEMU/重启或实际 M1 attempt/lease、用户/app-deps 验收。B1 2.2/2.3 仍 open；未确认新实现缺陷，未修改产品或 C1。
