## Context

原脚本 remap 使用相对源码前缀和 `$HOME/.cargo`，build-std 保留 rust-src 绝对路径。当前独立对照已确认路径映射会改变固件内容，尚未复现旧摘要；不能将路径差异视为全部原因，也不能将后来复用旧固件的记录当作重建证据。

## Goals / Non-Goals

消除当前机器目录布局对固件的影响，保留原供应链与严格摘要准入。不换 RustSBI 版本、不加补丁、不放宽摘要或平台门；编译成功不代表固件可交付。

## Decisions

1. 使用原已检查的源码、有效 CARGO_HOME 和固定 rustc 的实际 sysroot 确定映射。映射目标使用稳定逻辑路径，涵盖 rust-src；不从磁盘或环境动态选择产品 policy。
2. 两组干净构建必须改变源码与 cargo cache 路径，使用相同 toolchain/host、commit、lock、patch、config、features、target、flags 与 objcopy，比较完整 bin。保留工具版本和输入 SHA-256；原始日志只在 target/evidence 或 /tmp。
3. 保留旧失败和各候选摘要。仅在平台行为与原 boot/Guest 验证通过后更新期望值；SRST、timer、delegation、multi-hart、remote fence 与 startup 分别记录，不能借 SYSTEM9 Ready 单独代签全部平台面。
4. 若存在 D57 所指平台阻塞，保留候选与开放状态，向用户说明具体决策需要；不自行回退补丁链或更换版本。

## Risks / Trade-offs

两个 Linux 构建相同只证明该 host/toolchain 下的路径独立性，不能自称跨 OS 可复现。历史固件缺少环境元数据，不能唯一定位其摘要差异来源。完整 M1 仍受 ordinary MM、运行期与其余原验收门约束。
