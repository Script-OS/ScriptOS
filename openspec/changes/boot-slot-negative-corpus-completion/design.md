## Context

slot parser 和 crypto verifier 是 authority-free 机制。HiveBase 将认证 header 包入私有 attempt-bound 类型，经 exact WRITE/FLUSH 提交 InFlight 后读取并核验 payload，之后才铸造 authenticity/source lease。SoS 私有消费入口再重算 bundle/object 摘要并核独立 machine profile。测试纯机制时不能构造同值 receipt 并声称获得了生产 authority。

## Decisions

1. 复用现有测试构造器，保持一份合法 header/roster/bundle 正对照。恶意 key/signature case 必须先通过 header 格式校验、命中 roster，再分别验证不可解码 key、small-order key、noncanonical signature 的拒绝；一般 bit flip 的已有覆盖继续保留。
2. 补 header 的短/长块、未知 version/algorithm、零或超 ceiling bundle、checked range overflow/end 越界等定向输入；按规范区分 parser 拒绝与签名拒绝。输入仅在测试内构造，不引入另一份 wire parser、跨模块测试 authority 或持久 fixture 生产链。
3. 断言这些输入无法返回成功认证 header/成功 payload verification。纯机制没有 generation/inventory/driver owner，不能用它宣称完成全链零副作用或硬件故障闭包。
4. 如新负例意外通过，先记录现状与规范依据，再另立实现 change。本项不改目标接口、签名链、policy 或正常启动预算。

## Validation

运行 `shared --lib --features machine-generation` 的 slot 定向语料及相邻 control/bundle/manifest/provenance 回归；确认实际 case 名称及数量，禁止把零匹配当通过。保留 argv/feature、stdout/stderr、RC、source SHA 与环境允许列表，清理初始不存在的自有 Cargo target。OpenSpec strict 和限定 diff 检查通过后才勾选完成。HiveBase 26 项候选测试本轮未执行，不把源码声明或 arm64/RV64 汇编结构推断写作实际编译失败。
