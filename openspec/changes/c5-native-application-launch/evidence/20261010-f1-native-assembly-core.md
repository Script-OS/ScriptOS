# F1 2.1p：Native Assembly 记录与恢复核心

## 交付范围

原 assembler owner 的无权威持久前置已实现：唯一 Shared `SOSASM01` codec 包装完整 `SOSWSEL2` ObjectId/长度、原 StoreId/workspace 和 exact Package winner/Ref sequence。记录为 `112 + 72*n` 字节，沿原 forest 上限至多 64 个不同 revision、最大 4720 字节。原 112-byte ActionReference 仍固定 source；不反向存储 NativeLoadPlan 或把内容摘要截断为本代运行名字。

共用恢复核心读取实际 AssemblyHead 的 exact record/source，核完整长度、原 RawObjectId、store/workspace 与 Head sequence；认证缺席才返回空，短读、损坏或读失败不能降为缺席。source forest 与 publication 表核双向完整 revision coverage；原 Package 观察可以重排，所选 revision 的全部重复观察必须具有相同 winner/sequence。

本项不发布 AssemblyHead，不取得闭包，不产生批准、grant、LaunchAuthority 或 NamespaceHandle。操作 journal/CAS、真实 Native adapter/同目标 consumer、BP1/BP2、MM Prepared、普通 Start、guest 及总 2.1/F1/M1 继续开放。后续复用 Package M1 的永久 published-closure 合同，见[原 owner 接点](../assembly-persistence-design.md)。

## 实际验收

- Host-v1：Shared **632/0/0**，system-services **404/0/0**；总 **1036 passed / 0 failed / 0 ignored**，45 suites、43 个实际 `Running` 二进制，完整保留 85200600 字节。六项 codec 和六项 recovery 测试覆盖错误 scope/Ref、长度/ObjectId/损坏、完整 coverage、重复 winner/sequence 冲突及失败前输出不变。publication fixture 明确为合成事实，不证明实际 Package claim。
- 同一份 **Source641** 在测试前后和 RV64 编译前后全字节相同。原 pinned nightly、offline/locked 的 RV64 `no_std --lib` check **RC0 / 16.045373 秒**。仅验证库编译；未链接 Entry、重跑 Native13 或执行当前 guest。
- 全部 **1329** 个实际 compiler 文件、原 **217** 个 emitted artifact 文件及上述实际执行二进制均完整读取、保留和核对。随后只删除本轮拥有的 target，释放 **541996792 字节**；原证据与源码保持稳定。
- 原 `openspec validate --strict`、`rustfmt --check` 和 `git diff --check` 通过。Root terminal-v1 **RC0**；独立 reviewer 的 core-v169 完整验收未确认该有限核心必须修正的缺陷。

## 不可变证据

证据根为 `/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1`。

| 工件 | 字节 | SHA256 |
|---|---:|---|
| `f1-native-assembly-terminal-v1/actual.json` | 3416 | `4cd5f3627dccbda49549e28f35a5d85d55e62bd2c60e17487b6c3ef7fd40caf0` |
| `f1-native-assembly-terminal-v1/proof-input-bindings.json` | 805629 | `a7f10ac88f694bfac779252d02ee681b4d2510a183d7bbce9b5d0c83e5d78e2a` |
| `f1-native-assembly-host-adoption-v1/receipt.json` | 332429 | `810b6fed846ac3538b0baef410dcd844b5420113a8676944b33f95dcbdcdc70e` |
| `f1-native-assembly-rv64-check-v1/receipt.json` | 1728 | `bf28afc17fccd8c35a2244af03b110c7127a83230c3d48fd15ff5e83d6b2415f` |
| 独立 `native-assembly-core-v169.json` | 1339217 | `94e181e84bb6b17a0a386e78e4d716882a074a8eda4c09bdaeaf23012d24b8fc` |
| 独立审查保留 receipt | 3155 | `c44cbbffd1e01f5fd112143426da306d4236f96042b1ba9a61963c1685320822` |

完整可移植证据见 [manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-native-assembly-manifest.json)：2792645 字节，SHA256 `047bd82c04b5cdbe791aeab1cc9fada14800422adf6338512285e8d6d42c3a22`。四个分片合计 128282821 字节；730 个新 member、2717 个逻辑 payload，其中 1904 项按完整字节/SHA/mode 复用原归档。十二份前置归档逐 member body、SHA/mode、gzip CRC/EOF 与 tar 零尾重新核验；新归档同样核验。私钥和 raw 磁盘 payload 未读取或打包。
