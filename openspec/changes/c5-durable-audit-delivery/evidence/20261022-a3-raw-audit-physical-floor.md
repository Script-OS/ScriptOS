# A3：RawStore 为下一整批 SYSTEM Audit 保留物理页（有限切片）

## 合同与边界

63 MiB normal 区的前一条连续重启反例在 Audit `CommitObjectPut` 前只余 102,400 B；当前同形写入至少前进 106,496 B，详见[就绪探测与容量边界](20261022-a3-audit-readiness-probe.md)。只读 `DescribePhysicalHeadroom` 不预约后续两个 Raw generation；此前单独在 Audit Seal 前查询的候选未合入，见[准入复审](../reviews/20261022-a3-admission-reserve.md)。

本片沿 RawStore 唯一运行期 durable 提交入口，取得已规划 generation 的实际 `proposed_anchor`。对除 SYSTEM Audit 域外的已授权请求，在第一笔 Block Write 前核该 anchor 后的可分配数据页，保留一个完整 99 条 Audit ObjectPut 与 Head CAS 的上界；不足时返回 `ResourceExhausted`，沿原 `recover_before_device_effect` 恢复未改动的 mounted owner。SYSTEM Audit 自身可以消费这段保留空间。服务单线程串行处理 Raw 请求，检查与后续设备写入之间没有另一笔 Raw 物理写入。BootSession 在 Audit 发布前，保持原 bootstrap 路径。

批次 record 以 64 KiB 最大值和 2,144 B Raw object header 计 17 页。两个 generation 各取 Receipt COW 17 页；ObjectPut 另取 Object COW 17、Ref COW 17、record 17，CAS 另取 Ref COW 17；两个 generation 各取完整 allocation tree 页数、一个 transaction 页和最多一个新 segment header。对当前 63 个 segment，allocation tree 为 3 页，合计 **112 页 / 458,752 B**；对支持上限 1,023 个 segment，allocation tree 为 26 页，合计 **158 页 / 647,168 B**。实际 plan 仍按已有 `write_set_page_count()` 预检其 Block 尝试预算；该物理下限独立于域逻辑 charge。

## 验证

- Host：`cargo test --offline -p scriptos-system-services --bin scriptos-raw-store --features 'm1-audit-durable package-verification' audit_floor_tests` 通过，覆盖 63/1,023 segment 算术与非法容量；`git diff --check` 通过。
- 用户授权的既有 Ed25519 测试密钥用于正式 generation77。原生产器完成 28 步签名构建，Native Stack/SP 门通过，`source_inputs_unchanged=true`。`completed.json` SHA-256 为 `a399ff877eb0b32a95b130fc475b12bbaa05bd14acb7e9a85d8fb05b36c6076e`，source SHA-256 为 `f04fcc97fb6750c6d2dc781d03fea142b155d469b980f4ca98bf59f079270177`；输出保留 `/private/tmp/scriptos-m1-a3-physical-floor-generation77-20261022-output`。生产器的 `runtime_admission=false` 是原边界，运行验收由 Guest 单独给出。
- 同源严格联合 `--native-namespace-mainline --ordinary-completion-consume` Guest 为 **PASS**：九个规范 Ready、Namespace complete/finish、Completion consume complete/finish，共 1,516 事件；GDB/QEMU 均 0，1,131.317 秒，无超时，`inputs_stable=true`。`receipt.json` SHA-256 为 `120c55c6ea86a550762dba56f1c0b52cf836e31579e2c91645c45ab05898a664`，停止盘与观察日志保留 `/private/tmp/scriptos-m1-a3-physical-floor-generation77-20261022-guest-completion`。

## 未代签

该 Guest 的物理余量远高于保留线，未实际触发低于下限的拒绝，也未覆盖临界满盘或同盘持续重启。保留线只覆盖一次 SYSTEM Audit ObjectPut+CAS，不包括更早 Pending 的跨层 Start、kernel 2,048 创建序窗口、未来批次净增长或 NORMAL Audit 自己的持久空间；普通高低水位、可恢复暂停、真实满盘停止仍需 A3 2.3d/2.3r 验收。A4/A5、NORMAL B3 与完整 M1 不由本片关闭。
