## 1. 审计与提案

- [x] 1.1 核对既有预算裁决、cfg 源码、正式 gate 与正常正式 ELF ABS anchors，区分 kernel/Native VU 和 C3/C4。
- [x] 1.2 交付独立文档同步提案及原文件 SHA/anchor 证据，同次回填 umbrella 当前审计入口。

## 2. 文档修正

- [x] 2.1 同步 plan §2 当前预算句、调度正文 §2.21.2 的当前 formal/dispatcher budget；从 Native recipe 移除无关 kernel budget 副本并指向 runtime policy，保留 legacy 和带日期 checkpoint。
- [x] 2.2 检查 OpenSpec引用及历史 checkpoint 保留情况；源码、容量和启动工件未改，详见 [证据记录](evidence.md)。

## 3. P3 源码注释 follow-up

- [x] 3.1 修正 review v325 确认的 `verify-formal-abi.sh` 两处当前 C4 240KiB注释，写清512KiB Thread/idle、496KiB live-token 与16KiB reserve。仅第994/1027行变化、行数相同、非注释字节完全一致；`sh -n`、OpenSpec strict、diff 与独立v327有限复核通过。原已完成 docs-only 阶段、历史 C3事实及所有可执行门值保留，不新增 runtime 验收声明。原件和失败预检查记录见[证据](evidence.md#2026-10-12-p3-源码注释-follow-up)。
