# ScriptOS 工作移交记录（HANDOFF）

> **历史会话快照，禁止作为当前入口或状态来源。** 生成于 2026-08-17，其中 Git
> 状态、启动模式、任务结论和下一步均已过期；仅保留追溯价值。当前入口依次为
> `docs/ARCHITECTURE.md`、`docs/NATIVE-ABI.md`、`docs/PLAN.md` 和
> `docs/IMPLEMENTATION-GUIDELINES.md`。

## 1. Git 状态快照

- **HEAD** = `619ec4f`（"docs: 多 hart 调度演进（D56-D64 §2.9）+ coreutils 路线图入档"）。
- **未提交改动（全部属于 D57 固件升级线，已 review 但未 commit——是否提交由接手者/用户决定）**：

| 文件 | 状态 | 内容 |
|---|---|---|
| crates/boot/build-fw.sh | M | 新固件链（rustsbi/rustsbi @ b317b309 + nightly-2026-05-11 + 补丁恰一项策略 + sha 锁 ad5ed6154c61… + 内容级补丁校验 + 负向路径） |
| crates/boot/fw-patches/{aclint,fast-trap,getchar-nonblock,nakedasm-srst}.patch | D ×4 | 旧链补丁全部删除（新链不需要） |
| crates/boot/fw-patches/rustsbi-prototyper-medeleg-delegation.patch | ??（新） | **唯一保留补丁**（D57-A 决策：恢复 medeleg bit2/4 委派——32 行 diff、实际 = 移除 2 行清除调用） |
| crates/boot/run.sh | M | 固件路径→rustsbi-prototyper.bin、D57 文案、头注释（em-dash/-smp 2/Sstc 三事实） |
| crates/hivebase/src/{csr.rs,trap.rs} | M | stimecmp 写原语 + configure_traps 写 stimecmp=MAX（Sstc「boot 即挂起 STIP」适配，1 行 + 注释） |
| crates/README.md | M | D57 扩展（**注意：仍写「零补丁 / cbbca751…」——旧文案，接手时需同步为「补丁恰一项 / ad5ed615…」**） |
| docs/PLAN.md | M | D57 全记录 + 三线并行规划行 + preflight 阻断段 |

- 旧固件回退面：`target/fw/rustsbi-qemu.bin`（sha 94978ea4…）与源码树原位保留；**回退必须固件+hivebase 成对**（hivebase 的 stimecmp 行在旧固件下 illegal-instruction）。

## 2. 系统现状（已达成）

POC 路线全部收口（`docs/PLAN.md` 路线行）：FS-1 / N1 / M1 / M2 / FIX-HS / W1 / M3+N2+N3 / W2 / 三模式 debug 分级 / W2-FIX 交互修复 / rotate 首入门控——全部架构师 review 通过，已 commit 于 `4252841`（里程碑）。

**启动三形态**（`crates/boot` 目录）：
- `./run.sh` = VERIFY（'V'，全场景 + 全判定，-smp 1）
- `./run.sh interactive` = 纯净 NORMAL（'N'，零 debug 噪音，仅用户可见输出）
- `./run.sh interactive-debug` = 'D'（应用级 debug，承载全判定集；`sh normal_retry.sh` 跑此模式）

## 3. 验证基线（当前真实状态）

| 门禁 | 状态 | 备注 |
|---|---|---|
| VERIFY | ⛔ **阻塞于回归①**（D1 相位 D2 OK 缺失；签名 "[P1] PM reply FAIL"） | 我方既存 bug：p1.S 假设 PM 回复先于 P3 hello（D31 只保证同接收者 FIFO）；新固件相位漂移使时间片边界确定性落入窗口。**修复 = 下一步第一任务** |
| 'D'（interactive-debug） | ✅ 通过（D57-A 后 2/2 attempt-1；run crash 链闭合，crash invalidation 恰 3 零 PANIC） | 回归②已修复 |
| 'N'（interactive） | ✅ 通过（零噪音断言 + banner + W2-FIX 序列判定） | 1 次环境性 flake 记录（demo net GO 后 IPC 队列消息损坏，重试即过，已入档病类） |
| SRST | ✅ 10/10 退出码 0 零 panic | 新固件 |
| 构建 | ✅ 五 crate + apps 零警零错（rustup stable 咒语；固件 nightly-2026-05-11 独立） | |

## 4. 固件升级决策链（D57，全部已定）

1. 评估结论：旧 rustsbi-qemu 仓库已归档；新路径 = RustSBI Prototyper（rustsbi/rustsbi @ b317b309），SMP/IPI（HSM hart_start + sPI send_ipi）实测全绿。
2. 我方适配优先原则：构建 shim 类 4 补丁全废（工具链升级替代）；SRST 上游已修；getchar 上游原生非阻塞。
3. **唯一保留补丁**：medeleg 委派恢复（D57-A，用户确认）——新固件无条件清 medeleg bit2/4 遮蔽 hedeleg（QEMU 交付序 medeleg 先于 hedeleg），VU 非法指令改投 M 态软件转发（零 H 处理）→ mret MPV=1 落入 HS stvec → PANIC。补丁 = 移除 2 行清除调用；bit9（ecall-from-HS）与 bit6（store-misaligned）留 M 态。
4. 平台事实漂移（已入档）：em-dash 双编码消失（判定截断兼容零迁移）；-smp 2 boot hart 随机（QEMU 竞速）；Sstc boot 即挂起 STIP（hivebase stimecmp=MAX 适配）；stvec 目标需 4 字节对齐。
5. 新 sha = `ad5ed6154c6171c54aee5d69bbbba615ae6215ad60f82fe24a7d55c348008f42`。

## 5. 下一步任务（按序）

### N1-回归①修复（第一步，阻塞项）
**回归①：VERIFY D1 消息序失同步**——p1.S 假设 PM 回复先于 P3 hello（D31 契约只保证同接收者 FIFO，不保证跨发送者序）。修复候选（架构师裁决 **A 优先**）：
- A）p1.S 序无关收包（正当所有者 sos-kernel）：P1 的 recv 不再假设先 PM 后 P3——缓冲/判别 sender 后按序处理；
- B）service_pm handle_create 先回复后负向（窗口缩 ~50µs，残留 flake 面，不推荐为主修）。
验证：VERIFY 全判定回归 + 'D'/'N' 不回归 + SRST。文件面 = sos-kernel（p1.S 或 trap/proc）+ 必要时 service_pm。

### N2-三线并行启动（回归①修复后）
| 线 | 任务 | 文件面 | 规格位置 |
|---|---|---|---|
| A 特权线 | SM S1：pick_next hart 中立契约（R2）+ guest 状态机四分（D61）+ 饥饿 watchdog + R8 输入串行化重构（idle disarm 若需内核改动则延后） | hivebase/boot/run.sh；**sos-kernel 零改动红线（D58）**；禁止改 RR 语义/VERIFY 判定/引入锁 | PLAN Task SM S1 行 + ARCHITECTURE §2.9 |
| B 应用线 | Shell-app（D54）：`/bin/shell` 替换 NORMAL 服务 shell（第 14 命令 + pm boot exec 链 + VERIFY 保留服务 shell + 判定迁移） | apps/service_pm/service_shell/run.sh | docs/SHELL-APP.md（架构权威）+ PLAN Shell-app 节 |
| C OS 依赖线 | 清单 ① vfs offset+len 读（P1 命令前置） | sos-services vfs 协议 + shared 契约注释 | crates/apps/ROADMAP.md §4 ① |
- 并行约束：run.sh 判定面——S1 纯追加先行、Shell-app 迁移随后（轻量错峰）；QEMU 验证串行使用（端口 18001 + 宿主负载敏感）；S1 后接 S2 preflight 二期（per-hart CSR 矩阵/hvip-mip quirk/UART RX 中断/console 并发）→ S2-1..6 central（-smp 2 验证/-smp 4 验收）。

## 6. 环境与操作纪律（接手必读）

- **构建咒语**（系统 crate）：`cd crates/<x> && RUSTC="$(rustup which rustc --toolchain stable)" "$(rustup which cargo --toolchain stable)" build --release`；apps 加 `--target riscv64gc-unknown-none-elf`；固件 = `./build-fw.sh`（幂等，sha 校验）。
- **QEMU 纪律**：每轮后 `pkill -f qemu-system-riscv64` 清理；netdev socket 端口 18001 独占（并发 QEMU 必冲突）；NORMAL 注入 = `sh normal_retry.sh`（自适应等提示符）；interactive 模式本身不注入（stdin 直通）。
- **flake 纪律**：已入档环境性类（F2 首轮转 scause=0xc 家族已由 FIX-HS 根修；残留 = demo net IPC 队列消息损坏类、宿主高负载时间片边界落入打印中段类）——平静重试 + 如实披露。
- **判定纪律**：VERIFY 判定 = grep 存在性 + 计数（death 恰 6 等）；B/VU 证据行可被轮转切分 → 归一化流（LOG_FLAT/W2_FLAT）或 HS 侧原子行锚点（W1/W2 review 先例）；判定行纯 ASCII；迁移必须「等价迁移」并逐条入档。
- **历史关键裁决**（细节在 PLAN.md 对应行）：FIX-HS 双根因（trap_priv/vsepc）；W2 demo net 裁决 A；W2-FIX 探针 20ms spin 零 VSTIP 终稿；三模式 'V'/'D'/'N'；内核 entry.S t1 保存次序修复；B-clone/B-ramdisk 布局。

## 7. 接手第一批动作清单

1. `git status` 确认与本文一致；`git log --oneline -3` 确认 HEAD。
2. （可选，建议）commit D57 升级线（10 修改 + 1 新补丁，先修 crates/README.md 的旧 sha 文案再提交）。
3. 修回归①（p1.S 序无关收包）→ VERIFY 全判定回归通过。
4. 三线启动（A: SM S1 / B: Shell-app / C: OS 清单①），每任务按 PLAN 的九字段规格 + 架构师 review 闭环。
5. 里程碑表（PLAN §5）：M5（多 hart）= SM S2 central 验收。
