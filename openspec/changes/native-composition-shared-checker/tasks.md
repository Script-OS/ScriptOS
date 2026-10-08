# Tasks

- [x] 1.1 核完整纯 checker 的最小模块闭包、可见性、测试/fixture/borrow 边界，迁入既有 no_std+alloc core，host 共用同一实现。
- [x] 1.2 原 shared RawStore owner 提供 canonical payload hash，seed 与 composition 用同一函数；保留原 bytes/域及 claim/ref/authority 区分。
- [x] 2.1 保存并通过原 host signed-fixture/canonical/placement/codec 门及 core unit/doc、实际 RV64 none-elf 编译；固定证据与 scope，见[验证记录](evidence/20261008-native-composition-shared-checker.md)。

本 change 验证完成后单独 commit/push，再只清理本片独占 Cargo 产物；完整 F1/F2/M1 继续推进。
