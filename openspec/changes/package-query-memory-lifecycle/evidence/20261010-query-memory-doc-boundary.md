# Package query 内存边界文档同步

本片只完成 task 1.3。根据已提交 `fc2be39cc959f0ffa2db601088bfe51ac6360e54` 的实际 allocator、AnonymousMemory、Package receive 和 Raw owner 路径，同步 Package protocol、F1 content-input design 与本 change 的立项背景。

可恢复分支须同时满足 Ready、active query binding、MM/local backing quiescent 与已核准 typed cause。Commit 容量拒绝须 Close/exact abort；取消或超期须整个 request 从未 Start，且 owned snapshot Close/exact abort 成功。MM 使用原 query absolute end/epoch 与 ABI14 OWN_GUARD，query Drop 保留 committed backing，其余不明确 custody 保持原失败出口。历史 AuditUnavailable 只描述原实施检查点。

独立只读检查固定13项当前源码/文档与4项修改前文档，前后字节稳定，16个检查通过。检查同时发现历史段落仍称“当前阻碍”，Root 在物理核对固定输入后修正。最终两份 OpenSpec strict 与 diff check 通过，635项 producer 源输入仍等于 source59。详见[可移植读回](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/package-query-memory-lifecycle/evidence/20261010-query-memory-doc-boundary.json)。

本片无 Rust、ABI、机器 policy、fixture 或资源上限改动，不重跑 Cargo/Native。完整1.2、真实 Native 容量/Buffer/后续服务2.2及完整2.3保持开放；Raw Start 背压修复单独记录与验证。
