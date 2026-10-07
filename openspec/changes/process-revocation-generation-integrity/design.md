# 原 owner 中闭合可复用 Process 代际

## 决定

保留 `object_revocation_authority` 现有完整 type/slot/generation RawHandle 编码，Process 的最后可用对象代际为 `RawHandle::GENERATION_MASK`。普通和 boot 共用 arena，不能只修 boot marker 或让不可编码槽在 ordinary first-fit 中反复获选。不截断、不回绕，不在撤销编码失败后补另一份身份。

## 同一事实的消费点

原 boot capacity abort 和三条 typed completion 保留原先释放、CompletionRecord、pending ACK 与 permit 处理顺序，末尾按相同有效边界决定 Vacant 或 Retired。allocator 不把 pending ACK 或退休槽视为可用。exact completion/tombstone 查询及 ACK 重放继续沿原记录，必须能处理最后可编码代际；旧 exit 或 stale ACK 不能释放新对象。正式 artifact 的 `FormalProcessPublication` boot abort/D90 projection 与 lifecycle 的原事实一致，不能增加第二个 Process owner。

## 验收

用原生命周期 fixture 种入边界，执行原 typed completion/ACK，再经普通 Prepare、self Stage 和非空 Commit 观察下一有效槽。plain/published 两条 completion 在 mask-1 与 mask 执行边界正控；unpublished 尾部通过同一原 helper 的源码检查及既有 rollback/full-suite 控制对账，没有新增独立边界执行。AddressSpace 关闭使用既有 focused ACK fixture，不代表物理 D90 teardown。boot abort、pending ACK、exact/错误/stale ACK、最后合法代际、不可编码 Vacant 跳过与普通相邻复用均有功能控制。正式 publication 的 abort/finalize 两条投影独立对账。

caller ProcessHandle 的 RawHandle 编码属于 caller HandleTable；Process ObjectRef 代际通过实际 table resolve 取得。24 位对象代际上限来自原 process_revocation 对 ObjectRef 的编码，不能把两个域等同。baseline2 生产部分与固定 parent 相等，红/绿完整测试模块相等。红测试在 loop 的首失败处停止，绿色控制才完成各内部支路。首次测试配方编译错误独立保留，不算功能反例。适用 host/RV64 编译、独立 review 与 OpenSpec strict 后单独 commit/push。

## 范围

源码审计不是执行证据；本 change 不关闭 B1/B3、完整资源 freeze、普通应用或 guest/M1。其它 u32 域不能按文本搜索批量改为24位。
