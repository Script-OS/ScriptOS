# F1 2.1j：原 Assembly operation journal 与完整历史恢复核心

## 交付范围

唯一 Shared `SOSAOJ01` codec 以固定 224 bytes 记录原 workspace assembler 的 Prepare/Committed/Aborted：原 business operation token、exact base ObjectId/Ref sequence、candidate record/长度及原 committed Head sequence。canonical 编解码拒绝零标识、半零 base、未知 phase、尾随和保留位；编码失败前不修改输出。ordinal、raw mutation operation ID、Ref sequence 和 kernel AssemblyRevision 保持各自原含义。

共用恢复核心独立核本地 store/workspace、认证 session anchor 和两个实际 Head，在 caller 的有界私有 scratch 中读取完整原 journal 链。逐条复算 RawObjectId、相邻 phase/参数/base，拒绝跨历史 token 复用。journal 缺席仅与 AssemblyHead 同时缺席成立；读失败、短读、损坏或预算不足不能降为空历史。当前 Prepare 的 unchanged exact base 保持 pending；reply-loss 的 candidate 必须晚于原 Prepare journal Head。Committed/Aborted 保持原结果，历史终态不对今日 Head 重算。

本项只交付 bytes/身份/历史事实。实际 Package 永久 published closure、自域 claims/business Ref、journal writer/AssemblyHead CAS、取消决定、批准、grant、NamespaceHandle、MM Prepared、ordinary Start、guest 和总 2.1/F1/M1 继续开放。真实接入沿[原 owner 设计](../assembly-persistence-design.md)，不以合成测试签实际保留或调用权。

## 实际验收

- Host-v1：Shared **639/0/0**，system-services **409/0/0**；总 **1048 passed / 0 failed / 0 ignored**，45 suites、43 个实际 `Running` 二进制，完整保留 **85497720 字节**。新增七项 codec 和五项完整历史测试覆盖错 scope/Ref、严格长度/保留位、失败前输出不变、原参数漂移、丢历史、跨旧 Prepare 的 token 复用、当前与历史 Head 区分及 unchanged-base pending。
- 同一份 **Source644** 在 host 和 RV64 编译前后全字节相同。原 pinned nightly、offline/locked 的 RV64 `no_std --lib` check **RC0 / 12.320823 秒**。只验证库编译，本项未链接 Entry、重跑 Native13 或执行当前 guest。
- 全部 **1329** 个实际 compiler 文件、原 **217** 个 emitted artifact 文件及上述实际执行二进制完整读取、保留和核对。随后只删除本轮拥有的 target，释放 **544060561 字节**；原源码和保护证据保持稳定。
- `openspec validate --strict`、`rustfmt --check` 和 `git diff --check` 通过。Root terminal-v1 **RC0**；独立 reviewer core-v170 完整验收未确认此有限核心必须修正的缺陷。

## 不可变证据

证据根为 `/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1`。

| 工件 | 字节 | SHA256 |
|---|---:|---|
| `f1-assembly-operation-terminal-v1/actual.json` | 3280 | `f2985dbe6a712558c109306e26db8f32f220e36b6ff42015bc0bb7ac47f15d4c` |
| `f1-assembly-operation-terminal-v1/proof-input-bindings.json` | 813544 | `841ea5cc8806dcbcc1720068e8ff5ed641ceab1dd2b8709ff4bae0338db6d07a` |
| `f1-assembly-operation-host-adoption-v1/receipt.json` | 338437 | `254882dea1582e7fa0bcf3f2b31cfc5eabcffe8b27f2b07fe4ab7a2e5793a837` |
| `f1-assembly-operation-rv64-check-v1/receipt.json` | 1751 | `60abfdaaddd0e2be2621e54b7c03dbaa5afa0ef85518c42b9800f37ce45c98bb` |
| 独立 `assembly-operation-core-v170.json` | 1363993 | `dfb2ee0a73b5b6df32c7d15092a8a2fb9d51b805a0df2af0ddafd412ed294bbb` |
| 独立审查保留 receipt | 3149 | `afdb7857ee7cd1ee1644590c6ff4604cf66fc949c0ba87126e7f4bbd2a653552` |

完整可移植证据见 [manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-assembly-operation-manifest.json)：2676581 字节，SHA256 `cbbffe1b3b419ab401902f80957eae6ef1ccbb100aa3c94ec1266a322c53a589`。两个分片合计 **77113884 字节**；350 个新 member、2727 个逻辑 payload，其中 2312 项按完整字节/SHA/mode 复用原归档。十三份前置归档逐 member body、SHA/mode、gzip CRC/EOF 和 tar 零尾重新核验；新归档同样核验。私钥和 raw 磁盘 payload 未读取或打包。
