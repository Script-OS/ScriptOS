# 命令前端审计证据

本目录对应[27项审计](../../20261004-command-frontend.md)和三个 PROPOSED 项目，修复未实施。

- `inputs.json`/`inputs.zip`：执行前719个仓库物理输入、34个foreign tracked文档；包含本轮实际118项本地dep-info路径，不包含外部依赖和工具链的完整字节。
- `inventory.json`/`root-check.json`：51个原测试声明/实名、Root独立重算命令集合、输入哈希与执行对账。库存代理的内建表误述已明确撤回，不沿用旧结论。
- `runs.json`/`supplement-runs.json`/`raw-execution.zip`：原argv/时间/RC/输入检查与完整日志。全workspace metadata的离线缓存失败保留，no-deps修正不改Cargo.lock；两个原test各执行一次。raw zip保留初版/修正版runner和checker，不保存继承环境值、Cargo缓存或binary。
- 两份 raw argv consumer 仅生成metadata，绝未调用；原补全API12条观察另计。PM的两个函数定义逐字包含在安全Vec/RefCell adapter中，记录4条实际模拟写入观察；准备阶段的带mem参数草稿没有执行，保存在zip内并明确标注。
- `source-slices.json`/`language-sources.json`/`atlas.json`：编号物理源码、Rust标准库安全契约链接与限定Atlas结果。缓存行号只作导航，不作为当前物理事实。
- `publication.json`/`owned-documents.zip`：13份本轮report/proposal/design/tasks/config和两份导航的准确自身插入；导航从HEAD加自身插入暂存，不包含34项foreign设计改动。
- `validation.json`/`cleanup.json`：四条原OpenSpec strict与仅删除本轮新建的Cargo/observer cache路径。缓存读数是清理前大小，不是峰值。

历史只读复核：`python3 openspec/changes/poc-to-target-cutover/reviews/evidence/command-frontend-20261004/verify.py`。追加 `--current` 核对当前源码、foreign（导航去除本轮插入后）及本轮文档；日后合法变更可能使当前模式失败，不改变冻结证据。

不包含guest、RV64目标构建、QEMU、错误VA/UB执行、启动后登录或普通shell/应用/`/app`/`/deps`运行验收。
