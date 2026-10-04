# RawStore Receipt 准入与 I/O 顺序合同同步

## Why

`persistent-raw-store.md` §6 称 Receipt admission 发生在“任何COW分配、Buffer读取或block I/O以前”。但同文 §5.2 要求从 current Receipt root 下降核对后才读 business tree，正式 `walk_mutation_admission` 也必须用 provider-owned read Buffer 读取 authenticated Receipt pages，再完成 Fresh/Replay/Stale 分类。笼统禁止任何 Buffer/block 读取，使准入自身所需的 metadata 读取也成了违反条款。

## What Changes

仅明确 §6 这句的边界：准入可以读取当前 Receipt tree 所需的 exact authenticated metadata；分类完成前仍禁止 business tree 消费、caller payload Buffer 读取、COW authoring/分配及持久 Write/Flush。Replay 只走 canonical terminal validator，不再读取 business tree 或重做 mutation。

本项只同步 §6 的准入 I/O 边界，沿用 §5.2 和当前 owner 顺序，不改实现或放宽身份、digest、当前 generation、deadline 与完整性检查。核对依据见[证据记录](evidence/receipt-admission-order.md)。

## Capabilities

`skip_specs: true`；调和同文已有具体流程与笼统措辞，不增加操作、ABI 或新的准入 authority。

## Impact

修改限于架构 §6 该句及本 change 文档；Root、shared verifier、Buffer custody、COW、Receipt wire 不变。R26 的审计记录见[RawStore 审计](../poc-to-target-cutover/reviews/20261003-persistent-raw-store.md)。其它当前状态与 segment 时机分别立项，不混入本项。
