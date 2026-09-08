# StateSchema 声明格式 v1.0

状态：ordinary package的私有状态声明格式，shared有界codec与manifest对象联合校验已实现。
它描述包拥有的格式与协议，不是平台通用数据库schema语言，也不解释safe中的实际数据。

## 身份与职责

StateSchema是[完整package manifest](package-manifest-v1.0.md)的ObjectKind=8原始对象。
ObjectHash/byte length承诺完整bytes，State表选择scope、schema object和可选migration entry。
同一schema可以用于User或Workspace scope，scope选择另进入manifest；schema不携带UserId、
WorkspaceId、SafeBranch、grant、write lease或当前safe head。

包负责实现格式、数据校验、初始化、兼容和迁移行为。Package Store解析完整声明，核对其
不可变内容身份；它不证明任意Native/WASM代码正确实现正文，也不把正文解释成可执行策略。
实际状态验证、迁移结果及旧lease回收继续通过各自运行事务完成。正文中的路径只描述布局，
不能作为namespace binding或权限来源。

## Canonical bytes

所有整数小端，header固定24 bytes，后面恰有六个length-prefixed UTF-8字段。

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSSTAT1` |
| 8 | 2 | wire schema major，固定1 |
| 10 | 2 | header bytes，固定24 |
| 12 | 4 | 完整对象byte length，必须等于实际输入长度 |
| 16 | 4 | 包自有state format revision，非零u32 |
| 20 | 2 | 字段数，固定6 |
| 22 | 2 | reserved，固定0 |

每个字段是`u32 byte_length || exact UTF-8 bytes`，无terminator、padding或额外extension。
字段必须按以下顺序完整提供；某项无额外行为时也须明确说明，不能用缺项或空字符串表示。

| 序号 | 字段 | 应完整声明的内容 |
| --- | --- | --- |
| 0 | Layout | 对象/目录/record布局、编码、字节序、字段和版本标记 |
| 1 | Invariants | 合法值、内部一致性及坏数据的处理边界 |
| 2 | Initialization | 空branch的初始化、默认数据及失败结果 |
| 3 | Compatibility | 可以读取/写入的exact格式及不支持输入的行为 |
| 4 | Migration | 迁移输入输出、验证条件、失败与提交协议 |
| 5 | Concurrency | 读写/更新的并发约束；不能覆盖平台单branch write lease规则 |

每字段1..8192 bytes，必须是合法UTF-8、非纯空白，以一个LF结束，不能以两个LF结束；
除LF外禁止Unicode control字符（包括NUL、CR、TAB、DEL），每行不得以ASCII空格结尾。
允许正文内部换行与空格缩进，不做trim、Unicode normalization、换行转换或字段重排。
最大对象长度为`24 + 6 * (4 + 8192) = 49,200 bytes`。截断、超长、尾随bytes、错误
magic/revision/count/header和非零reserved均拒绝；encoder在任何错误时保持output不变，
成功只写声明长度，保留尾部。

state format revision属于包的声明，不是全局schema ID；相同数字不证明两个正文兼容。
格式正文变更，即使该数字不变，也产生不同schema/PackageRevision。不能由数字增大推断
需要或已经完成迁移，也不能由文字推断拥有旧branch的访问权。

## 摘要和manifest联合校验

独立schema digest固定为：

```text
BLAKE3("ScriptOS State Schema v1\0"
       || u64LE(complete byte length)
       || exact complete schema bytes)
```

它与manifest ObjectHash使用不同domain，不能互换。后续StateBinding引用exact schema时，
需从已核对的原始对象取得该摘要，不接收未经内容验证的任意digest。

`PackageManifest::check_objects`先检查每个实际对象的长度/hash，再解析全部StateSchema对象，
包括未被State表引用的对象。schema错误返回Contract，长度/hash错误返回ObjectContent。
State表原有scope顺序、有效object kind和migration entry引用检查不变；没有migration时
index仍必须0。校验不读取或修改实际safe数据，不生成branch、lease或迁移完成receipt。

## Corpus与实现

`crates/shared/src/state_schema.rs`提供无分配、no_std parser/encoder，`package-format`
feature提供摘要。独立Python `struct.pack`生成的655-byte
`crates/shared/tests/fixtures/state-schema-v1.bin`描述counter.dat：8-byte `SOSCNT01`加LE u64，
初始化为零、溢出拒绝、单写lease及同schema复制边界；它是完整声明样本，不是已执行的迁移。

corpus覆盖逐字golden、非对齐输入、UTF-8、全部截断、长度/保留字节/文本反例、最大字段/
总长度、失败零写入、所有字段和format revision的摘要敏感性，以及诚实重hash的坏schema
无法通过manifest。Native联合测试另验证相同ELF可携带不同state声明/scope/migration选择，
这些变化改变self revision并使旧provenance失配；不把synthetic metadata签名称为真实状态实现。
