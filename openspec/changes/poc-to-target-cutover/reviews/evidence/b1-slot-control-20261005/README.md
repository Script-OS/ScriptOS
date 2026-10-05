# B1 slot/control v2 与 host 签名准备：独立复审收据

本包固定 `2e3bea17d1304abf08a42a79f93d8a7a6a2e49ce`。报告见[16接点复审](../../20261005-b1-slot-control-review.md)。

- [inputs-and-results.tar.gz](inputs-and-results.tar.gz)：81 个 regular members，4,747,868 logical bytes；压缩 3,996,207 bytes，SHA-256 `5c4dbcd4008e288b676ecbc1de6fbb765a933f0e2eef9c1d4eb5edfb924e0783`。
- [manifest.json](manifest.json)：逐成员 bytes/SHA、执行范围和归属。
- [report-qa.json](report-qa.json)：独立 archive/Git/计数/strict/链接核对。

解包后的 `host/source.tar.gz` 是 636 项完整冻结 workspace 输入（21,394,157 logical bytes）。`host/input-manifest.json` 逐项保留 Git commit/mode/blob/bytes/SHA；包含原 Cargo.lock 及包装编译引用的三个 machines 文件。Root 的独立命令、list、stdout/stderr、RC、工具版本与 feature tree 均在 `host/`；原锁执行前后相同。

三条 feature tree 的初始摘要误把 UTF-8 字符数标为字节数，现按原输出文件更正为 751/2,668/9,384 bytes。`host/test-summary.initial-character-counts.json` 保留原摘要，`host/byte-count-correction.json` 记录逐项变化与不变的输出 SHA、argv/RC/测试结果；未重跑 Cargo。这是收据计量更正，不是 OS 或测试失败。

实际定向测试为 shared boot-handoff 10 passed/255 filtered，shared boot-auth 11/262，packaging source 4/136，全部 `--locked --offline`。shared 两组各匹配一个既有 topology 测试，具体函数在 list-names 与 scope accounting 中；不能记为静态预估的 9/10 或把重复 feature/内部 assert 加总。完整 shared/packaging suite 只转引实施代理 snapshot，Root 未复跑。

`host/gate/` 的 default/details 实际均 RC1：PID/Message 808/800、raw HPA/GPA 624/610。459 项 eligible 源文件及独立 checker/baseline 执行前后逐 Git 对账；没有提高阈值。RC1 是拒绝，不能写成整机通过。

`snapshots/` 是固定提交的 16 份 spec/task/实施证据与架构交接；`patches/` 是两次实现的原 Git 差异。`git-inputs.json` 对照其模式、blob 与摘要。`production-boundary.json` 指向嵌套 workspace 中的实际 producer/consumer 源码：旧 v1 authority 仍在，M1 machine preimage、真实两 kernel、attempt/lease/Ready 未接线。

未使用外部私钥，未执行 raw 签名、QEMU、同盘重启、完整 formal/cross/ELF、M1 durable attempt/local lease 或登录/shell/app-deps。之后发布的 identity 对照与设计记录、其他工作树改动均排除。B1 2.2/2.3 保持开放，本包只接受无权威 codec 与 host header 准备。
