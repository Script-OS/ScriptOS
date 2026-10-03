# WASM runtime 审计证据

源码基线 `4eeec5b43136444f2a256fbe483ab631855cbf2a`。范围为WASM-1目标、旧D46解释机制、package outer schema与当前Native closure接缝；正式runtime未实现，未执行guest/QEMU、签名、Rust Core target或Component/WIT。

- `baseline.json`、`inventory.json`：20个初始输入SHA与5项唯一相关测试声明；15个源码/Cargo输入与Git基线一致，工作文档另按捕获SHA记录。
- `source-slices.json`、`documentation-context.json`：24段物理源码、4份目标/范围上下文；每行保留原文与一基行号。scoped导航的缓存偏移已用物理源码纠正，不据local call graph推断全仓缺失。
- `execution-summary.json`：三次Cargo尝试、5项唯一实际通过、运行前后身份和资源清理，以及8个模块的两套执行结果。首次metadata命令RC1是argv分隔错误，0项测试；补跑独立成功。首轮runner错误后修改过，原始journal/argv/stderr是执行事实，空列表上的all_passed不能算验证。
- `cases.json`、`observer.rs`、`independent-node.cjs`：8个合法Core module字节、原源码host观察器与独立engine验证/执行脚本。observer的绝对path绑定本次checkout；异地复验须显式重绑源码路径并核对SHA，不能悄悄以修改的实现替代本次输入。
- `raw-execution.zip`、`raw-execution-members.json`：首轮、补跑和数值观察的原始命令/状态/日志/脚本字节及成员SHA。仅压缩归档，没有丢弃RC1日志或把修改后的runner冒充执行时版本。
- `external-rule.json`：已核实的primary Core数值/trap规则链接及取证边界。规范给出应有语义；本地实际行为由host源码观察和独立Node engine证明。
- `validation/`、`publication.json`、`manifest.json`：OpenSpec strict、22行/本地引用/输入/zip/有效模块与范围核对、最小共享索引操作和文件成员SHA。

两个signed division溢出模块当前解释器返回Ok(5)，独立engine均trap；六个控制只核对trap/return分类，不宣称完整数值结果/validator符合性。5项既有host测试成功也未覆盖这两个缺陷。

专属Cargo缓存分别113,096/72,444KiB已清理，observer自有binary551,240bytes亦删除；不改OS实现、ABI、预算、锁文件、权威正文或原task状态。新signed-division change为PROPOSED，尚未实施。
