# A3：RawStore 为下一整批 SYSTEM Audit 保留物理页（有限切片）

## 合同与边界

63 MiB normal 区的前一条连续重启反例在 Audit `CommitObjectPut` 前只余 102,400 B；当前同形写入至少前进 106,496 B，详见[就绪探测与容量边界](20261022-a3-audit-readiness-probe.md)。只读 `DescribePhysicalHeadroom` 不预约后续两个 Raw generation；此前单独在 Audit Seal 前查询的候选未合入，见[准入复审](../reviews/20261022-a3-admission-reserve.md)。

本片沿 RawStore 唯一运行期 durable 提交入口，取得已规划 generation 的实际 `proposed_anchor`。对除 SYSTEM Audit 域外的已授权请求，在第一笔 Block Write 前核该 anchor 后的可分配数据页，保留一个完整 99 条 Audit ObjectPut 与 Head CAS 的上界；不足时返回 `ResourceExhausted`，沿原 `recover_before_device_effect` 恢复未改动的 mounted owner。SYSTEM Audit 自身可以消费这段保留空间。服务单线程串行处理 Raw 请求，检查与后续设备写入之间没有另一笔 Raw 物理写入。BootSession 在 Audit 发布前，保持原 bootstrap 路径。

批次 record 以 64 KiB 最大值和 2,144 B Raw object header 计 17 页。两个 generation 各取 Receipt COW 17 页；ObjectPut 另取 Object COW 17、Ref COW 17、record 17，CAS 另取 Ref COW 17；两个 generation 各取完整 allocation tree 页数、一个 transaction 页和最多一个新 segment header。对当前 63 个 segment，allocation tree 为 3 页，合计 **112 页 / 458,752 B**；对支持上限 1,023 个 segment，allocation tree 为 26 页，合计 **158 页 / 647,168 B**。实际 plan 仍按已有 `write_set_page_count()` 预检其 Block 尝试预算；该物理下限独立于域逻辑 charge。

## 验证

- Host：`cargo test --offline -p scriptos-system-services --bin scriptos-raw-store --features 'm1-audit-durable package-verification' audit_floor_tests` 通过，覆盖 63/1,023 segment 算术与非法容量；`git diff --check` 通过。
- 用户授权的既有 Ed25519 测试密钥用于正式 generation77。原生产器完成 28 步签名构建，Native Stack/SP 门通过，`source_inputs_unchanged=true`。`completed.json` SHA-256 为 `a399ff877eb0b32a95b130fc475b12bbaa05bd14acb7e9a85d8fb05b36c6076e`，source SHA-256 为 `f04fcc97fb6750c6d2dc781d03fea142b155d469b980f4ca98bf59f079270177`；输出保留 `/private/tmp/scriptos-m1-a3-physical-floor-generation77-20261022-output`。生产器的 `runtime_admission=false` 是原边界，运行验收由 Guest 单独给出。
- 同源严格联合 `--native-namespace-mainline --ordinary-completion-consume` Guest 为 **PASS**：九个规范 Ready、Namespace complete/finish、Completion consume complete/finish，共 1,516 事件；GDB/QEMU 均 0，1,131.317 秒，无超时，`inputs_stable=true`。`receipt.json` SHA-256 为 `120c55c6ea86a550762dba56f1c0b52cf836e31579e2c91645c45ab05898a664`，停止盘与观察日志保留 `/private/tmp/scriptos-m1-a3-physical-floor-generation77-20261022-guest-completion`。
- 从该 PASS 停止盘按原 verifier 的 `--restart-from` 和父收据 SHA-256 串起第一次严格同盘重启，**PASS**：九个 Ready、Namespace 与 Completion complete/finish，1,477 事件；GDB/QEMU 均 0，1,188.107 秒，无超时且输入稳定。子收据 SHA-256 为 `9f3ce077cda23d1a7038a871005a366b3de58fa1ca0657459f0135cd10667afd`，停止盘保留 `/private/tmp/scriptos-m1-a3-physical-floor-generation77-20261022-guest-restart1`。
- 再从该子盘严格重启，**FAIL**：1,800.514 秒超时，输入稳定，只有八个 Ready / 17 个公开事件；QEMU 返回 0，GDB 未自然退出，未出现 Namespace/Completion 标记。收据 SHA-256 为 `9608154006225643d62ba1c823c8a7100caa936918eb9e5c40b585ddad42ef27`，停止盘保留 `/private/tmp/scriptos-m1-a3-physical-floor-generation77-20261022-guest-restart2`。该收据没有报告具体服务状态或预留门是否触发，不将超时归因为物理页不足。
- 在第一次 PASS 停止盘的独立副本上做只读 GDB 诊断：SYSTEM Audit（role 3）的公开 trap frame 在第八个 Ready 后调用 `ProcessExitDeclare(status=22 WrongState, reason=9)`，对应 `audit_persistence::persist` 的原统一失败出口。该诊断事件 SHA-256 为 `5c142988399c33b3c7d2ea30b9ed2df020e9ec692b1d5478b11ba78dd1d20d68`，保留 `/private/tmp/scriptos-m1-a3-physical-floor-generation77-20261022-debug-restart2-exit`。聚焦追踪从同一父盘复制的新独立盘观测到 Audit RawStore `CommitObjectPut=7` 的 exact Invocation Start、Wait、48 B `TakeResult` 与成功 Close；canonical envelope 为 `transport=Success`、`provider=ResourceExhausted(6)`、`delivery=Success`，两个业务标量为零。聚焦事件 SHA-256 为 `ad84f3ff1035887af8a48be81c6d854988aa979b27340bbeb8d79bb44be3aa71`，保留 `/private/tmp/scriptos-m1-a3-physical-floor-generation77-20261022-debug-restart2-audit-result`。两次诊断不是严格运行收据；该 provider 状态也不能单独区分 Raw 的物理 plan 耗尽、请求内 Block 工作预算或本片的余量门。

### 失败盘的只读物理锚复核

2026-10-22 直接读取严格第二次重启停止盘 `run.raw`，在镜像偏移 `68,157,440` 与 `68,161,536` 取得相邻 RawStore anchor 页。两页的 `SOSRST01` magic、`SOSRCM1!` 提交标记及页前 4,080 字节的 CRC32C 均正确；字段位置按当前 `RawStoreAnchor::parse_intrinsic` 读取。较新 anchor 为 generation 971、session 4，已提交容量 `66,060,288` B，allocation cursor `65,961,984` B，只剩 **98,304 B / 24 页**；另一页为 generation 970、session 4，cursor `65,933,312` B，剩 `126,976` B / 31 页。镜像中的 RawStore 区起点与页尺寸均按原格式对齐，两个 anchor 在同一区的 A/B 槽位。

同形 99-record Audit 写入在先前原盘诊断中至少需 `106,496` B / 26 页（见[就绪探测与容量边界](20261022-a3-audit-readiness-probe.md)），已经超过新 anchor 剩余的 24 页。这个独立盘面读数证明本次重启已逼近真实物理满盘，并支持 `CommitObjectPut` 无法完成新代；它仍不证明 RawStore 内部具体在哪个 `InvalidAllocationCursor` 或请求预算分支返回，也不把后续超时全部归因于该分支。当前物理下限只约束非 Audit 写入，Audit 自身持续批次仍可耗尽最后空间。

## 未代签

首启和第一次重启未观察到下限拒绝。第二次同盘重启未通过；已定位到 Audit 在 Seal 后的 `CommitObjectPut` 收到 `ResourceExhausted`，但未定位 Raw 内部首因，也没有临界盘下非 Audit 写入的效果自由拒绝证据。保留线只覆盖一次 SYSTEM Audit ObjectPut+CAS，不包括更早 Pending 的跨层 Start、kernel 2,048 创建序窗口、未来批次净增长或 NORMAL Audit 自己的持久空间；普通高低水位、可恢复暂停、真实满盘停止仍需 A3 2.3d/2.3r 验收。A4/A5、NORMAL B3 与完整 M1 不由本片关闭。
