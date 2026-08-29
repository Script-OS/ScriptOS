# 接口与格式版本规则

> 状态：**权威版本治理规范**。适用于 `docs/interfaces/` 中的 normative specification、
> 对外可见的 runtime contract identifier，以及架构正文引用的命名版本。具体 wire/ABI 的
> 字段、布局和兼容能力仍由各自规范决定。

## 1. 唯一命名形态

正式发布名统一写成 `vMAJOR.MINOR`，两个分量都是从 1 开始的十进制整数：

```text
<contract>-v1.1
<contract>-v1.2
<contract>-v2.1
```

文件名使用 `<name>-vMAJOR.MINOR.md`，标题、运行时契约选择值和正文中的规范引用使用同一
版本。旧的 `<name>-vN` 不是另一条仍受支持的版本线；本轮把现有未分 minor 的基线直接命名为
`vN.1`，不补造 `vN.0` 文档或兼容别名。Git 历史负责保存旧名字。

纯数字字段和文档发布名必须区分。一个字段若写作 `KernelABIRevision = 4` 或
`format_version = 1`，除非该规范明确给出独立 minor 编码，它表示 **major family**，不是把
`4.1` 或 `1.1` 塞进整数后的替代写法。magic、domain separator 和 format tag 中已有的 `v1`/
`01` 同样是 major-family 标识；minor 命名迁移不改这些 bytes。

## 2. 何时推进 major，何时推进 minor

`MAJOR` 表示不向后兼容的破坏性变化。下列任一情况都必须推进 major：

- 删除、重排、改义已有字段、operation、状态或错误；
- 改变已有合法输入的结果、权限或持久恢复解释；
- 新增旧实现无法安全忽略的 mandatory 数据或行为；
- 改变大小、对齐、endianness、magic、domain、digest 输入或校验规则；
- 当前格式没有扩展机制，而变化会影响 wire bytes、持久状态或调用者可观察语义。

`MINOR` 只表示同一 major 内的新增，并且必须后向兼容：

- `vM.n` consumer 必须继续接受并保持所有 `vM.m`（`m <= n`）合法输入/调用的既有语义；
- 新字段、operation 或能力必须是显式 optional、可协商或由旧路径自然缺省，不能成为旧
  producer/consumer 完成原有操作的新前置条件；
- 新能力未被选择时，输出必须仍满足该 major 的旧合同；未知 optional 项按该接口明确的
  ignore/unsupported 规则处理，不能由调用方猜测；
- 只改文字、勘误、例子或测试而不改变 normative 语义时，不推进版本。

“代码可以同时解析”不等于兼容。若旧实现会误解新数据、错误授权、错误恢复或只能靠 fallback
猜测，变化就是 major。项目默认不为 major 变更保留 dual parser、旧 runtime route 或兼容 alias；
需要过渡部署时必须另立 ADR，明确双轨期限、权威和删除门。

## 3. 当前只编码 major 的格式

现有 Native ABI、kernel bootstrap ABI、boot resident gateway 与 storage formats 的数值
`version/revision` 字段均保持其当前整数值，并解释为 major。它们的规范发布名从 `vN` 迁移为
`vN.1`，不会因此改写磁盘、寄存器或 control-page bytes。

这类格式若没有已经规范化的 optional extension/negotiation 位置，就不能做 wire-affecting minor
发布：纯文档新增可以保持同一版本，wire 或 mandatory 语义变化必须直接进入下一 major 的
`v(N+1).1`。不得把 reserved bytes 偷用为 minor 扩展，也不得把 decimal `1.1` 乘倍率塞进原
`u16 version = 1` 字段。

## 4. 变更流程

每次版本变化必须在同一变更中完成：

1. 更新权威架构语义和 ADR，先判断 breaking/additive；
2. 更新 normative specification、唯一 wire source、producer/consumer 与 strict tests；
3. 更新文件名、运行时 contract identifier、所有链接和示例；
4. major 变化列出旧 decoder/route/alias 的删除项；minor 变化增加旧 minor 输入继续通过的证据；
5. 全仓扫描旧 live 名称。历史说明可以保留，但必须明确是历史版本，不能继续充当当前入口。
