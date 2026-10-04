# RawStore 当前实现与证据说明同步

## Why

`persistent-raw-store.md` §7 的无日期当前陈述仍称正式 root 停在 mount 步骤4以前、不能提供 `SOSRAWST/v1` 或发布 Ready；STORE-1 的当前 Evidence limit 仍只承认旧 DiskBackend 的 host 机制，否认 typed block、boot recovery 与 durable receipt 的证据。

当前正式入口已经遍历 selected transaction、current/base tree、record/ref/receipt 关系和 exact write-set，提交 Open/RecoverOpen 后安装唯一 `RawStoreServiceOwner`，再发布 Ready 和进入 Receive。原 C3/C4 出口另有受限 guest 验收；本轮101项 host tests不替代那些执行证据。架构 §7 与格式 §6.2 的“八类session transition”也遗漏现行 operation 9 ObjectRelease 的范围说明。

## What Changes

仅同步上述当前状态段及两处 transaction operation 范围说明，引用同一源码/原出口证据，并区分纯核心、正式接线、原 guest 出口和本轮 host 验证。保留带日期的撤回及中间切片历史、authority-free fact 的限制和全部 mount/持久性要求。

本项仅同步已有实现和验收的当前投影；STORE-1 保持 ACTIVE，不开放 C5 apply，不宣称普通用户、Grow、Close、cleaning 或真实硬件持久性已完成。范围按[证据记录](evidence/current-evidence.md)核对。

## Capabilities

`skip_specs: true`；已有合同与实现状态的投影同步，不增加需求、wire、authority 或服务。

## Impact

修改范围只包括架构 §7 的该当前段、STORE-1 当前 Evidence limit，以及架构 §7/格式 §6.2 两处旧 operation 范围措辞。其它说明 verifier 局部输入限制的条件句仍保留；Rust、预算、ReadyContract、ABI 与长期 task 勾选未改。

证据见 [RawStore 逐项审计](../poc-to-target-cutover/reviews/20261003-persistent-raw-store.md) R24。segment generation 和 receipt admission 顺序的合同冲突各自另立项。
