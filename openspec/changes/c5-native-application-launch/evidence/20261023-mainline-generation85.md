# M1 当前 main 的签名构建与普通主链复验

2026-10-23，`main` / `origin/main` 均为 `d3b1fc553f479207a9bf785cecfb5eeda64f54d9`。指定 handoff `codex/completion-consume-handoff-20261020` 指向 `06e1a08e37c0f1fa0dcd83a398d19cc6c9480640`，已是 `main` 祖先，无须重复合并。本次复验使用用户授权的现有 Ed25519 测试密钥，密钥留在 checkout 外，未复制到仓库或证据目录。

## 正式工件与 Guest 收据

- `build-m1-machine.py` generation 85 的 28 个正式调用全部通过；SYSTEM/NORMAL 两侧 kernel、13 个根 ELF、Hivebase 和 Native Stack/SP 门均通过。`source_inputs_unchanged=true`，源码 SHA-256 `4e2ad20b3f359c7f8d6a4f2e7887b9a3edb107be98ad62ada9714f6e26e6bd04`。`completed.json` SHA-256 `8347a8857e21c8a4ead7baccc494b2d1ef2b5e509bbf428b7a3870d99c6c3ed7`；Stack/SP 收据 SHA-256 `bfb6eeff69eba5c4edf14c03e8c85391819c5434d382898a52cf2408f190ddf1`。工件在 `/private/tmp/scriptos-m1-mainline-generation85-20261022-output`。
- 同源严格 `--native-namespace-mainline --ordinary-completion-consume` 首启 **PASS**：九个规范 Ready，普通 Namespace 读取与 Completion 持久消费完成；1519 条公开事件、1017.805 秒、1800 秒门内，QEMU/GDB 均返回 0，`inputs_stable=true`。严格收据 SHA-256 `68bbcc355242314ed2ff52a6990d1a3a2f7502a52666133a231bfe9f1bab9aab`；停止盘和收据在 `/private/tmp/scriptos-m1-mainline-generation85-20261023-guest-completion`。
- `openspec validate c5-native-application-launch --strict` 通过。

这次正常路径复验确认上一轮已合入的 PM Reply 已知终态修改没有破坏主链；没有注入 Reply 到期/未知或第二条 canonical Start。此前 A3 同盘第二次重启在 Audit Seal 后 `CommitObjectPut` 的 `ResourceExhausted` 仍未修复，F1 完整 Source/ordinary MM/death/ACK、BP3 失败收尾以及完整 M1 均保持开放。本次不据首启 PASS 勾选这些父项。
