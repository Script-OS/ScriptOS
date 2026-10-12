# Assembler 同次完整输入的私有保留

## 范围

原 `2.1y.3a` 的输入前置。修改两个产品文件：`assembler_catalog.rs` 和原测试文件。复用原 `OwnedPackage`，以同次 verified winner 的完整 PackageRecord 替代 manifest 副本；manifest 从该 record 借用。完整 catalog、所有 objects/provenance 经原 checker 后移入同一 CollectedAssembly，随后由原 RuntimeAssemblyOwner 保留。没有第二归档、owner 或 registry。

原 selected-source checker、Assembly 持久化和 launch/accounting 路径不变。最后 Clock/epoch 校验与 MM outer clear 必须成功，候选才可逃逸。包按 catalog forest 顺序保留；selected-source forest 仍按 revision 匹配。测试在原 sink/window 已结束后逐项比较完整原 bytes、record ObjectId、forest revision 和独立私有 allocation，保留原 Clock/epoch/clear 拒绝回归。

本项未修改 Native17、Source/provider、MM wire 或 creator。MM 转交、独立完整 checker、普通 AS/费用/死亡、所有 Source、普通 Start 和 M1 仍未完成。

## 执行与限制

| 门 | 当前结果 | 范围 |
| --- | --- | --- |
| Host v2 | 12组，4809 passed / 0 failed / 31 ignored | 原 unfiltered library suites；不是唯一用例数或完整 workspace/integration |
| 九根 canonical Source caller Host v2 | kernel default1140/0/4、formal1357/0/5、services414/0/0；共2911/0/9 | 原 parser 消费实际 Native104 输入；HS presentation/resident 部分仍为 host harness |
| Native104 producer | 原20个 call labels，17份交付程序；13 Native projections、15次实际 proof 执行 | NORMAL PM/MM 在同一 fresh producer 中复用 Cargo；不称17次独立重编译 |
| 原 static budgets | SYSTEM/NORMAL 各53 kernel门及各16 frame拒绝；HS原13拒绝门 | 所有既有阈值保持 |
| 完整 compiler layouts | 原7150/新7150，6152 unique；无缺失或新增 | 原完整 type-sizes 原文也相同；不只核选定类型 |
| 实际 Guest | PASS，713.593212125秒 < 原1800秒；156 events、9 Root Ready | 首个同Source/frame/end的48次连续READ，0..21560B；actual全对象hash成功后retain并进入下一AcquireSource |

Assembler SP115808/131072，Package127712/130800，bootstrap65344/65536（剩192B），HS123552/131072。预算未扩大，bootstrap 余量仍须持续核实际新工件。

Guest 观察器只读公开 trap scalars、原事件和 ELF/source；未读 opaque Source/raw/key/private heap payload。原两个 success reducers 与 observation reducer 不变，69个合成负例通过。实际 collector/页账先于观察到的 Source 接续，但这不等于直接测得完整 heap 峰值或核过所有 Sources。QEMU/GDB RC0 来自外部 harness 收尾，不是机器 poweroff/clean shutdown 证明。

Pinned nightly 未安装 rustfmt。已安装 stable formatter 的新改动格式检查与 baseline diff 完全相同（只归一 header 路径/源坐标），没有新格式偏差；整文件 RC1 是既有 Source READ 格式，未改写该旧切片，不声称全文件 formatter PASS。

## 独立复核与证据

v324 接纳 final contract 和 exact2产品 diff、672源/foreign22、原 owner/Clock/clear 与完整 Host。v325 在清理前独立接纳 Native104 的原调用、预算和全量 compiler layouts。v326 独立接纳实际九Ready/首Source完整读取后接续、当前 canonical caller Host、仍在场的交付工件和 exact6文档候选；明确原依赖已清理与运行范围限制。仅本完整输入保留叶已勾选，parent3a与M1开放。

以下是 `target/evidence/` 原件 pin：

| 文件 | bytes | SHA-256 |
| --- | ---: | --- |
| `assembler-complete-input-retention-host-v2/receipt.json` | 381631 | `c05cb474e3ee1d46986954a48e602da94c5144063f72fc6055403d55c035ac7c` |
| `assembler-complete-input-retention-canonical-caller-host-v2/receipt.json` | 202278 | `5191271db0c2fb52bc1ac287bf8b8b0745832cef3ca67eafcb9ea7dace90c43c` |
| `native104-complete-input-retention-producer-v1/receipt.json` | 2316 | `a0305b16a914b2bcf8002b701db43436ba05a402b502ab549ccf3eeec69c9ec8` |
| `native104-complete-input-retention-static-v1/receipt.json` | 12957 | `c20475fa476cd1f658af029f42e83c5e34d048db828e2aef9820d81c11039e55` |
| `native104-complete-input-retention-layout-v1/receipt.json` | 349 | `61c332f7997f6b04a9809257ab92f6f51e58f3a02202822b1f6bebeb65aaa84a` |
| `assembler-complete-input-retention-guest-acceptance-v1/receipt.json` | 2962 | `2807afc2efe5d3d476d5e3904a013708e91ec1a97cf0ae68eaaee7891a4f489d` |
| `assembler-complete-input-retention-acceptance-v2/receipt.json` | 12268 | `282039eafa991752e01653601ab101fff5957126bf4678cc4bf508130fe80da8` |
| `root-f1-boot-issuer-joint-review-v324/final-contract-and-complete-input-retention-source-host-review.json` | 29421 | `9a52ebeec38a0df22d0965c973658f6b63d5f1eae99993a8b57d758f92797bc5` |
| `root-f1-boot-issuer-joint-review-v325/collector-native104-original-budgets-and-layouts-review.json` | 49359 | `49155d3c7ca004f87277bc2e6304fcfaf31ae0e9ad4ea988162aa27e76343829` |
| `root-f1-boot-issuer-joint-review-v326/collector-actual-guest-canonical-caller-and-finite-leaf-review.json` | 45768 | `4e1b59d39993548efa322907eeec36fda60ed7e2d4ece7360d33b31685aea5e9` |

`/tmp` 清理已移除 Native104 Cargo cache，68份 historical proof dependency/alias 原路径已不存在。其原执行日志、receipt 和清理前独立 v325 复核属于历史证据，不能称这些原路径当前仍在场。Root acceptance-v2 已重新核当前17份交付程序、各 copied `.d`、139份 proof outputs、Host实际 retained binaries/logs、672源和foreign22。原始 Source/raw/keys 与独有 Guest 材料继续保留。

失败版本保留：formatter v1 缺工具、canonical caller Host v1 预备路径错误、aggregate acceptance-v1 预期总数2910算错；后三者均未开始新的产品执行或改产品。成功使用 fresh v2/v3，不覆盖失败证据。

当前 C5 与 umbrella 的 OpenSpec strict、限定6文件 `git diff --check` 通过。P3旧栈预算注释已在原项目独立登记，未纳入本次提交。
