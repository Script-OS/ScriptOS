## 1. Apply前对账已完成

- [x] 1.1 核原脚本12类、`rg`状态/诊断、baseline与formal verifier调用点，冻结完整输入并区分真实超限和扫描不完整；不以本项解释当前profile或guest失败。

## 2. 限定修复与验证已完成

- [x] 2.1 在原扫描流程保留退出状态和可定位诊断；任一工具错误或部分扫描失败使整体门非零，禁止签收该类别为CLEARED或打印整体成功/zero，不改threshold、pattern、scope或运行时。
- [x] 2.2 用外部宿主对照覆盖有匹配、无匹配、空输出错误、部分输出错误及可可靠制造的读取失败，核default/expect-zero与原超限拒绝；保全argv/RC/原输出，运行真实default/details但不要求消除原债务。
- [x] 2.3 核限定diff、OpenSpec strict及证据归档，更新本项完成状态；不勾profile/C5/C6/C7或普通登录/shell/app-deps任务，不新增Cargo残留。
