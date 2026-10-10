# ABI11 machine profile 重投影（2026-10-06）

## 生成结果与当前 checked source

D125 原有 `build-c3-profile-source` producer 沿用 machine、workspace、compiler contract 输入与十一根发布版 ELF 工件。格式修复后两次独立生成的 `official-candidate-after-format.rs` 和 `post-format-round2.rs` 均为 140799 字节；Python `hashlib.sha256` 实测值相同。当前 `machines/qemu-virt-m1-profile.rs` 同为 140799 字节，三份逐字节相同，SHA-256 均为 `7b803fb1efa21ca959a67707e5a01241dc5687ddf470db6778e765caa9f668c6`。前一轮格式修复前候选 `official-candidate.rs` 与 `profile-round2.rs` 的 SHA-256 为 `782420f3b66c095f33fbde00840c00cf06c92723b13bd077a114a158866ebd78`，仅是中间 checkpoint，不代表最终 checked profile。

官方比较期间使用临时 `cmp` 捕获脚本保存候选：命中 profile 比较时复制 `$2`，再执行 `/usr/bin/cmp "$@"`，原样保留参数及返回码。仓库产品比较门未修改。完整候选、两次重放、命令/RC、原始日志、逐字段审阅和输入摘要均随本文证据包保存。临时目录只作为原命令中的历史路径，不是长期证据入口。

## 最终十一根 ELF 身份

下表由 `post-format-root-artifacts.json` 自动读取，顺序为 ROOTS canonical role 顺序：

| Role ID | 根工件 | 字节数 | SHA-256 |
|---:|---|---:|---|
| 1 | `scriptos-pm` | 43504 | `817c8e88e805b29ffb8fca058cd410e4ee60cebc5a7e981291682e85ab9c919c` |
| 2 | `scriptos-mm` | 678712 | `0c62bc9e482c038eceee00ae70f00511d457c6c3211d07cf68b81a4f0a17c4ee` |
| 3 | `scriptos-audit` | 46032 | `28bff924ca641c375d031dbcc1b2a6e44cc537ae1ad4266ad34994d516c5a88c` |
| 4 | `scriptos-block` | 86072 | `d8ec3aa9b04545511c238d769c838f0c394cce16e1c98f287626889ea5be215e` |
| 5 | `scriptos-rng` | 73088 | `354bf477a00a65595e479037bb7c3c70c10b9f9add8727dd7851462fe1b1cdcd` |
| 6 | `scriptos-raw-store` | 604352 | `ed21b3410587e254ff7788187058461838f1bc47e4a70a5b8e399cc41640e96a` |
| 7 | `scriptos-entropy` | 117424 | `54235b43947dde5848bf2b8c05be97e686ef50e6e72518487c6b1d4031dbee01` |
| 8 | `scriptos-package` | 363824 | `5dd61dbea8cf4cf234d4e794fe52ab20f69339a8d604789c9e0f032c173d3aa8` |
| 9 | `scriptos-identity` | 173056 | `c7a7ed91a0b6acc969d77c4a3c0b15f69a77fed21a264d4dd268322fe95c415c` |
| 10 | `scriptos-credential` | 109696 | `8bb51088e4aa89afee3641190503d35e26a87a628575dcfcab0fb11f9bd46371` |
| 11 | `scriptos-assembler` | 150024 | `6da4a0d36c4059770c7e849aba7a9d6dc3695d7c3820533654321082df03c6bf` |


## 投影差异审阅

`projection-review.json` 对 ABI10 旧 profile 到格式修复后 ABI11 最终 profile 的审阅结果为 55 个字段变化：每个 role 的 `kernel_abi_revision` 从 10 到 11，并且 `root_image_plan_digest`、`execution_context_digest`、`root_image_bytes_digest`、`package_revision_digest` 四个字段各变化一次。role 1–11 的直接依赖、角色顺序、InitialHandles、Ready contract、窗口、权限和预算等其余字段未变。

格式修复前后另有 12 个 ROOTS 字段变化，限 role 6、9、10、11 各自的 `root_image_plan_digest`、`execution_context_digest`、`package_revision_digest`。观察到这四个根的完整 ELF 身份变化，而十一根的 `RootImageBytes`（规范化加载字节摘要）全部不变；这里仅记录观测，不推断完整 ELF 变化的原因。`PackageRevision` 依其既有定义绑定完整制品。该字段审阅以及 value proof 见 `projection-review.json`。

格式修复涉及五个独特源码文件；机械 diff 为 22 行新增、26 行删除。642 项冻结输入在最终运行前后逐项相等；十一根实际 ELF 在最终复验首尾的身份一致，并与最终 producer replay 输入一致。F1 E0624 binary visibility 修复属于独立任务 2.3，不作为 profile 投影原因或验收证据。

## 官方复验记录

ABI11 重同步共经历三轮官方完整命令 `sh -x crates/boot/verify-formal-abi.sh`：

1. 首轮 `official-after-profile.log` 返回 RC=1，停在五个源码文件的 rustfmt 检查。
2. 五文件格式修复后，第二轮 `official-after-format.log` 返回 RC=1，停在 generated profile 精确比较；格式修复改变了四个根的派生摘要，已核验 profile 当时尚未重同步。
3. 最终同步后，`official-after-resync.log` 返回 RC=1。profile 精确比较、14 组宿主测试结果（3666 次通过执行、10 项忽略；该执行数不是唯一测试数）、交叉构建、ELF、调用图、栈预算和 rustfmt 均通过；官方原 architecture-debt 门以 `pid_message_ipc=808/800`、`raw_hpa_gpa=624/610` 拒绝。完整 argv 与 RC 见 `official-after-resync-command.json`。该轮未通过 architecture-debt 门。

上述 808/800 与 624/610 是既有 C6/C7 退役阻塞，不过滤、不更改基线。任务 1.3、2.1、2.2 仍开放。未生成原始镜像或签名原始镜像，未完成 kernel 根语义回读、QEMU 或挂载/重启验收。本证据记录 ABI11/C4 十一根投影，不代表 change 全部完成，也不是 M1 system/normal9/4 生成器工件。

## 实际编译产物与清理

最终实际交叉构建还保全以下四份 ELF，逐文件身份见归档 `final-artifacts.json`：

| 工件 | 字节数 | SHA-256 |
|---|---:|---|
| ordinary `sos-kernel` | 1426040 | `bad39689f4ac80661913346731f4fd9fe4673284cbdbce80a908bd27f8871648` |
| `boot-formal-c3` | 814696 | `42964b4b43a6fced63abc5272e18a9ae74edaf57fde4e4f1f25d58651b1ab199` |
| `sos-kernel-formal-c3` | 2443608 | `aafc34d689849bbb6245d4f4ba48a25d338a0f4f0631447631b43fd9a511661d` |
| `scriptos-native-contract-probe` | 20880 | `81a2c58f6b2228988b45ccb96c7b70f8316d6c634ca81668eb6103d836aea3c4` |

普通 kernel 的完整 ELF 身份区别于固定 `bc06a948` 的独立 binary 复验；该旧复验及相等的旧 ELF 继续限定原 Git 输入。本轮机械格式修正后的编译产物单独记录，不覆盖旧证据。

原 `openspec validate formal-profile-artifact-reconciliation --strict`、`openspec validate poc-to-target-cutover --strict` 和 `git diff --check` 均返回 RC=0。验证终结、工件拷贝与 SHA 核对后，仅删除本任务创建的 `/tmp/scriptos-abi11-profile-target`：文件大小合计 2011063589 字节，分配量 1978356 KiB，删除后路径不存在；共享 `target` 未动。清理收据在归档 `cargo-cleanup.json`。

## 归档

[完整证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/formal-profile-artifact-reconciliation/evidence/20261006-abi11-reprojection.tar.xz)为 3671820 字节，SHA-256 `6a3465a2d52864e884bb4a287ee3dfce55aac12459fd8fd073c021e48bd0cfd6`。共 67 个文件成员；`manifest.json` 列出的其余 66 个成员已逐一读回核对长度与 SHA-256。包内保存三轮官方日志、原完整命令/RC、两个代际的根 ELF、最终 boot/kernel/probe ELF、双次 profile、逐字段前后值、642 项构建输入与清理收据；不含私钥。
