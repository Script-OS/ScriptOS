## Context

catalog 服务直接使用 shared encoder 与机器 invocation policy。两者的 Buffer operation ceiling 都为1，provider 在复制回复前沿原 DescribeLocalWindow 消费该额度。Handle Borrow 和 WriteTransferred bulk custody 是不同层的约束；depth/reserved 为0不能推出 operation ceiling 也为0。

Package 的匿名 heap 接线已推进 grant/Ready 至5，assembler 的临时 heap 至6。接口 revision 和 observation wire 仍是1，不能将服务的 grant/Ready revision 连带写成接口或磁盘版本。

当前 Native Package 先恢复 journal、绑定独立 catalog，再验证所有历史成功闭包和当前 winners；成功后 Ready。assembler 每代重新取得 receipt 与 catalog 全文，核 binding、数量和 exact revision，再持久 preparation。最终 C4 验收已达到本窗口出口；普通用户路径继续受 D128/D131/C5 设计门约束。

## Goals / Non-Goals

**Goals:** 现行数值只有一份解释；当前证据准确区分 host corpus、静态 Entry 接线和原 guest 出口；PKG-1 ACTIVE 的剩余工作仍清楚。

**Non-Goals:** 不实施 Promote、新 verifier/cache/registry/GC、Assembly 激活或用户 admission；不增加兼容编码、抬高资源窗口或重跑签名/QEMU链；不删除 historical checkpoint 或重新裁决 first-published-wins。

## Decisions

1. catalog attachment 说明精确写为 depth/reserved=0、operation_budget_ceiling=1；解释额度由实际 DescribeLocalWindow 消费，与 provider policy 同源。保留 Borrow/RW、同 call deadline、Ordinary WriteTransferred 和 ReturnOnAnyTerminal。
2. Package grant/Ready 写5；assembler grant/Ready 写6。保持 Entry/接口/receipt/catalog/record/journal 的独立版本，不根据旧注释选择兼容 decoder。
3. 只更新四份文档的指定当前段。包存储架构中的 full manifest/corpus 和 raw mount 待接说明，应以既有设计门、C4服务接线和证据层级重述；未来 staged candidate 的实际 Promote、refs/GC 等义务继续保留。带日期的 §139 等历史说明保持原意。
4. 接口当前 phase 结论链接到原最终出口或有效 phase 锚点。receipt 本身只绑定 catalog/revision Ref，完整对象/current trust 仍为 provider pre-Ready 义务，不能把 Success body 解释为独立执行授权。
5. PKG-1 Status 保持 ACTIVE，描述 C4 无用户恢复/准备已完成，C5 用户包与装配执行待完成。其它 task、phase、VERIFIED 和 apply 状态不随文档同步变化。

## Validation

逐项对照 shared constants/descriptor/policy、producer 和实际 Entry；确认三个数值以及接口版本相互独立。按原 C4 出口链接核新盘/重启/消费者的实际范围，并保留本轮142项 host 通过、1项 ignored 与606次 raw Write/Flush快照的层级。检查本地引用、限定 diff 与 OpenSpec strict；简单文档同步不新增镜像测试或实现回归。

## Risks / Trade-offs

“Package 服务已运行”容易被误读成用户 Promote/执行可用；每个更新段必须同时写明当前两项只读操作及无用户 preparation 范围。当前状态与历史材料并存时，更新当前入口即可，不靠删除旧失败日志消除歧义。
