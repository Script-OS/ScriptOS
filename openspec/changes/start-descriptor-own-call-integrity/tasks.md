## 1. 原启动 OwnCall descriptor 门

- [x] 1.1 核对当前唯一 ABI、共享 parser 和五处生产 consumer；在原 StartPrepare/StartStageHandles 的 mutation 前拒绝 optional delegated parent，保留 InvokeStart 语义及独立 GrantRestriction codec。
- [x] 1.2 以两个真实 descriptor/launch route 验证合法 OwnCall 与 DELEGATED context 拒绝；覆盖 absent/stale/实际 Reply、已有 staging、HandleTable/AS/draft/coordinator/Move/Delegate/budget 原状态，保留正常 Commit/Abort/Close/D90。
- [x] 1.3 核当前 F1 target-self operation 的独立 OwnCall 合同与依赖，不以此项实现正式 assembler、Assembly、Namespace、MM Prepared 或 guest consumer；执行适用 host/实际 kernel binary cross 门并保全全部收据。
- [x] 1.4 OpenSpec strict、引用与 diff 检查；回填审计与原 LIFE-1 证据，清理专属 Cargo residue，保持 C5/C7 及登录/shell/app-deps 验收开放。

实施与同源 host/binary 收据见 [OwnCall 证据](evidence/20261006-start-own-call.md)。当前 ABI 12 的第六个 consumer（target-self op3）已在原 F1 4.1 独立拒绝 delegated context；本项只修原五个 consumer 中两个旧启动入口。正式普通 consumer、C5/C7 与 guest 保持开放。
