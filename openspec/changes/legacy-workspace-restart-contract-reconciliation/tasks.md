## 1. 说明同步（已完成；不表示正式 workspace lifecycle 已实施）

- [x] 1.1 对照 shared 返回字段、HS restart/create/allocator 与 ws app 消费者，保全低空洞反例。
- [x] 1.2 同步 shared/HS 的同 id/同 HPA 保证为受控 fixture 观察，注明使用 new_id 与 destroy 后 create 失败边界。
- [x] 1.3 核对 run.sh 的同地址断言只适用于其固定场景；只改注释，判定代码和值未变。
- [x] 1.4 检查差异只涉及说明，不加 reservation、兼容 API、运行时修改或新的测试。
- [x] 1.5 OpenSpec strict 与回填；不代签正式 workspace 创建、focus、重启或 M1 普通应用门。
