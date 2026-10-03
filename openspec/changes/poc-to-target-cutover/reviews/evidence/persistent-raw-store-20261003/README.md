# Persistent RawStore 审计证据

输入 HEAD `0bf5c98dd1c1c102b95276a21f875a72e1a57c40`；[报告](../../20261003-persistent-raw-store.md) R01–R27。

- `inventory.json`：17个物理输入、101条test声明的target/feature/行号与分类。声明本身不代表执行。
- `runs/`：六组原runner与逐组JSON、UTC/argv/受控环境、RC、stdout/stderr、实际test名称、源码前后SHA；101项通过，0失败/ignored。系统ScriptOS raw-store bin仅静态审查。
- `inputs/pre-edit.json`：27个Git baseline/工作树输入身份及共享文件的原先dirty边界；`status-before.txt`记录外国改动，不能视为本轮所有权。
- `source-slices/` 与 `inputs/source-slices.json`：从上述物理输入复制的带真实行号源码/规范证据；保留原bytes中的空白，不改证据来满足diff whitespace检查。
- `inputs/coverage-inventory.json`：26份既有报告的字面覆盖盘点。479个主表行不是独立合同计数，65个task字面映射不是全部验收；并行设计输入不授予apply。
- `validation/`：三个新提案与umbrella的严格OpenSpec验证及owned可编辑文件diff检查；原始结果保留。
- `shared-index-scope.json`：README/plan仅将HEAD加本轮owned增量生成index候选；工作树并行改动不整体入库。
- `manifest.json`：证据文件及报告/提案的完整SHA/bytes；[只读验证器](verify-evidence.py)从Git baseline重核声明、选中tests、原始输出、source切片、提案未实施和缓存清理。
- `verification-initial/`：核对器首版、初版manifest与独立失败复现。首版混淆清理前post-run与清理后状态，修正只涉及核对器；首个直接进程输出未单独归档，记录的复现不是冒充首次日志。

`runs/cleanup.json`证明专属target初始不存在、清理前650112KiB、删除成功并确认不存在。其它Cargo缓存、guest镜像、fixture和私钥未读取或清理。本轮未执行cross、ELF、QEMU、真实设备Flush或普通用户运行；原C3/C4执行结果只由原task/consumer审计提供背景引用。
