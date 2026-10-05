# B1 Device publication 独立收据

固定 Git `a02c84949f947fed88a0c9188f346218e2a9eeec`，父 `3fd9572435f811c7d1c58ac5418abcf6add34934`，候选精确2路径。完整86份 shared 输入、原patch、候选B1收据、所有编译/列表/测试日志和执行命令见[inputs-and-results.tar.gz](inputs-and-results.tar.gz)，每个成员与归档 SHA/字节数见[manifest.json](manifest.json)。Root另逐一重读86个Git blob与冻结输入比对成功；原 source-manifest.tsv 使用字面 `\t` 分隔，Root manifest 的结构化字段及 archive member 路径无需依赖其分隔格式。

Root委派的独立宿主复验：直接rustc默认配置，编译成功后列出222项、实际执行11个boot_policy tests，全通过，211 filtered。首个编译调用cwd/path组合错误，RC1与原stderr保留，随后纠正cwd的实际编译RC0；这是复验harness错误，不是OS编译缺陷。23 warnings保留。未启用boot-handoff；owner/中的default11和feature12日志由实现agent运行，Root仅复制并核其已登记SHA，不冒充独立执行。未执行Cargo、正式cross/ELF、签名或guest。

单独test binary不入归档；可按host/execution-log.md在自己的临时目录复编译完整sources。原86冻结输入与独立日志已封存后，Root仅清理其专属scratch的frozen/build，原日志和收据保留。不能将这次11项复验加成11个新测试，或用共享层画像校验代签B1 2.2/2.3及登录/shell/app-deps。

[报告QA](report-qa.json) 核111个成员/86个固定Git源、2路径patch及实际11/222/211计数；B1和umbrella strict均RC0，本地链接与限定diff/尾空白检查通过。QA没有重新执行测试。
