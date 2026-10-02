## Context

依据：`openspec/dev/testing.md` §1–5、umbrella tasks §5、closed-world §15.2.1、C4 implementation design、D130/D131。测试观察必须证明线性化结果，入口断点只能证明请求出现。最后一根 Ready 后没有下一根启动可间接证明其成功。

## Goals / Non-Goals

**Goals:** 最终输入的 exact 十一根成功提交、CryptoReady、同盘恢复及故障资源闭包可重复且无假阳性；记录证据等级。

**Non-Goals:** 不重做 C3、不执行 C5、不新增运行期测试 mode、日志驱动状态机、Ready 特权旁路或公开调试 capability；不据观察缺口推定实现错误。

## Decisions

1. 成功以提交后 ledger/原 receipt 真值为准，绑定 generation 与 root 身份；如果使用 syscall 返回观察，必须核对 success 与完整集合，并在最后一次提交后继续观察收尾。
2. host harness 自测必须包含：十次成功加一次拒绝、重复同根十一请求、最后一根尚未提交、提交后死亡、错代事件。这些不得通过。
3. 地址从 exact ELF 导出且验证符号唯一，不复用旧 offset 或已删除诊断静态。外部观察按原硬件断点纪律，禁止写 guest 内存或绕过授权。
4. 新盘与同盘重启使用同一最终 boot/kernel/profile 链；哈希变化只说明盘发生写入，不单独证明 preparation Head 幂等或内容正确。需回读原 Head/record 并核 exact 内容、sequence 和预期恢复行为。
5. 将 tasks 5.8 每个要求映射到独立证据；四新 root 的失败/PM 丢失与 D90/D130、Audit 终止预留逐项核对，缺项补外部实验或注明未达门。历史记录保留日期和输入身份。
6. raw 已用持久容量不足必须由实际 commit/admission 压力负例证明；单对象尺寸上限、staging 满、history 完整前缀上限与 MM capacity 各自记录。原分配器有 committed-capacity guard，不因缺负例推定功能错误。
7. Entropy initial Ready 先于后续 serve 的 CryptoReady，完整十一根 Ready 也不能替代其状态观测。首次 runtime RecoverOpen 与 no-user/normal preparation 须保留各自直接事实及确切输入身份；若只有推断，应如实标记缺口。

## Risks / Trade-offs

提交后观察可能依赖 ELF/内部布局，必须将版本身份与观察契约同时固定。保留原 stage-only harness 的小范围职责，新增 C4 入口不扩大其 pass 含义。现有缩放常量有历史用户授权，本 change 不撤销或继续放宽；真机窗口定稿仍沿原决策点处理。
