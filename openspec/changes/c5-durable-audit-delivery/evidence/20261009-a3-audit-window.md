# A3 2.3d.5：SYSTEM Audit 完整批次窗口

本证据验收原 Audit owner 窗口与既有 64 KiB Raw transfer 界的对齐，以及实际 host、ELF/profile、启动页数和有限资源门。2.3d、A3、F1 与完整 M1 继续 OPEN。

## 原窗口闭环

SYSTEM Audit 的原独立 zeroed Ordinary RW+NX owner mapping 从 4096 改为 65536 字节。shared 派生页数/字节、machine bulk profile、linker NOLOAD 精确长度、RootELF、C3 machine/profile admission、MM key-only Acquire 的 exact 地址/长度与 Ready preimage 同源。Acquire 的 request ID 仍为 1；page count 不是这个 ID。Ready collecting 域从 v2 改为 v3，EntryContract 仍是原 Audit v2。

原 `raw_put_object` 接受 caller 已批准的 window_bytes，在 Begin 前拒绝零或超过既有最大 transfer 的界。Audit 传 65536，Assembler 的 `put_object` 别名 caller 明确传原 4096；只有这两个 caller。writer 沿原 Begin/Chunk/Commit、同步 custody、canonical Chunk 拒绝后的 Abort 和 unknown-effect 停止。没有复制 writer、增加 owner 或 delegation。原 spool 1347584 字节、2048 条 record、99 条 batch、Raw 4 KiB 物理页、Block buffer 和累计工作 2048 上限保持。

合法最大 batch 为 192 字节 header 加 99 条 656 字节 record，共 65136 字节。现可一次 Chunk 写入、一次 Range 完整恢复；恢复仍核 Raw ObjectID、完整 verifier/header/total，再核最终 Head Ref。完整尾部损坏、错 ObjectID、header/Raw total、short/overread 均在最终 Ref 前拒绝，无后续写入。原 CAS/Head 漂移、lost Ack/new session、unknown-effect、collector 创建序和 exact Ack 门保留。真实 4 KiB 对齐的 64 KiB host 窗口测试还核未使用的 400 字节尾部未被写入。

九个 compiler 源相对 d4 均变化：system_boot、machine、linker、root_elf、c3_system_boot、boot_invocation、audit_persistence、audit_persistence_tests、assembler_raw。Python sort guard 在先行 e1 提交的基础上仅更新 audit_persistence/system_boot 两个完整文件 SHA；其余八个 namespace 文件和证明算法保持。这个十文件证明闭包与上述九个产品源 delta 是不同清单。

## 实际 host 与 producer

原 host-v33 四组完整配方使用 offline/locked、jobs=2、incremental=0、nightly-2026-07-20：services 322、shared 614、kernel 1250、packaging 419，共 **2605 passed / 0 failed / 30 ignored**，66 suites、64 个实际 ARM64 binary（保留 248759864 字节）。全部 633 源 before/after/current/frozen 与 producer16 一致。

host32 services 实际 Cargo RC101，执行 binary 为零；`--message-format=json` 的 stdout 记录 E0061：Assembler `put_object` 别名遗漏新窗口参数。修正此 caller；另将 checkpoint MAX_BYTES 的静态断言加上其模块实际使用的 `raw-store-format` cfg。host32→33 仅这两个源文件变化，原失败、源码与日志均保留；不把编译失败称为运行测试失败。

原 producer-v16 实际完成原 20 调用、17 输出、7 direct compiler include 的字节绑定。未更改 producer、原签名/准入或私钥。完整实际 Audit ELF/profile ignored test RC0，1 passed；拒绝缩短、放大、执行、只读及 file-backed owner window。该实际 binary 来自上述 host33 compiler-artifact。

| 原资源门 | 实际 producer16 结果 |
|---|---|
| Audit VU/call-depth | `_start` 21840 / 131072 字节 |
| kernel call-depth | bootstrap 64272 / 65536；全部 51 runtime roots 通过；D130 236720 / 507904 |
| HS stack | `_start` 123552 / 131072 字节 |
| Assembler VU/call-depth | `_start` 29744 / 131072 字节 |

最终五门（含 profile、补齐工具绑定的 HS-v18）均 RC0，输入 before/after 稳定，原 Native 函数、AWK、根集合及资源限额保持。Audit 原 unknown median3_rec recursion 与不完整 namespace 的尝试由独立 e1 先行修复/提交；旧、新 full-namespace 原 Audit 门及各十项负例测试见[证据](20261009-a3-audit-sort-proof.md)。此处只更新当前两个完整源码 fingerprint，不允许旧、新版本并列白名单。

## 原 startup 页界

Root stdlib reader 读取实际 producer15/16 BootBundle RootImagePlans/profile、完整九 root 及源定义的 startup 额外页，所有实际 producer 调用 RC0 且读取输入稳定。Audit 是 root index 2 / machine role 3；owner_mapping_index 3 是另一坐标。此前 Root 给草稿的 role4/index3 是转录错误，实际该位置为 Block。

Audit virtual/preserve/resident 页从 366/346/364 到 **381/361/379**，各增加 15 页，均低于原 per-root 1024。含 Package 原 512 页 startup arena 与 Assembler 按 source/record/catalog 算出的 39 页 scratch，完整九 root 从 2526/2197/2508 到 **2541/2212/2523**，低于原 workspace **4096/2560/2560**。resident 余 37 页，preserve 余 348 页；没有提高任何预算。这是初始映射和源定义 startup allowance 的核算，不是动态 heap 峰值、实际 MM 压力或新 guest 证明。

## 收据、清理与边界

Root execution adoption v5 实际 RC0，receipt SHA256 `95914e1e23b59d4c8c20f0f93500d21020f43cdb6c5e8de350d11f307e6cd723`。它实际重核四组 host、64 retained binaries、633 源、20/17 producer、五门、完整九 root 页投影和 target 清理。v1~3 stdlib readback 包装器错误（compiler JSON 通道、null warning code、错误的一源 delta 假设）保留，最终按原实际 schema 核对；未重跑产品门掩盖这些 readback 历史。Reviewer 发现旧 HS-v16 receipt 未绑定 LLVM 工具字节，故新增 HS-v18 对同一 ELF 执行原门；绑定实际 Python/readelf/objdump 的 resolved 字节、mode 与 alias resolution before/after。原 llvm-readelf 是 multicall llvm-readobj 的别名，必须保持 argv basename；Root v17 将 argv 改为 resolved basename 导致 `_stack_top` 解析失败，其实际日志保留。最终 v18 原 argv RC0、123552/131072、工具与输入稳定，不追认旧 alias 历史身份。

17 输出冻结后清理本轮 native-v16 target **1598063718 字节**；全部输出和受保护固件稳定。原 host target 保留复用，reviewer target 不清理。归档沿已提交 d4 manifest SHA256 `1412c80db8e068d4e816118213e3eb5981609283703d99ffe5581f5e95d9327d` 及其已绑定 d3 reference 引用 624 未变源，新增九个 current 源 blob 和完整 633 清单，保留旧源/host32/真实 host33/producer16/资源门。

独立 reviewer 已生成 host33 和 e1 full-namespace 的有限读回报告；后者明确此前 P2 name-binding 缺口已修复。另收到 producer16/profile/resource 报告 SHA256 `f6cc1632318cf1e647da224256a573f1c94019186b0ca0746514c0a2420ef683`，其指出的旧 HS 工具收据缺口已按上述新执行补齐。Luna note v1 将产品九源 delta 与证明 namespace 混淆且漏说新 Audit 类型界；Root 拒绝该草稿，修正版 v2 与原草稿均按 UNRUN 历史保留，最终中文 note 由 Root 根据实际九源 diff/收据写成。报告随本轮保留，Root adoption 的实际核验单独记录；不把未执行草稿当作接受。

本片不证明全局未来工作预约、正净维护额度、终止预留、普通高低水位、MM query 生命周期、持续压力、NORMAL、普通 Start/login/shell/app/deps。正在进行的新 SYSTEM9 first/restart 由原 F1 独立门验收，不包含于本片归档或勾选。

## 最终封存

Root final archive v2 实际 RC0：**515 tar members / 514 payload**，gzip **94941499 字节**，三个不超过 40 MiB 的分片，完整 tar stream **457062400 字节**。重拼 hash、全部 regular member 大小/mode/SHA、源 after 稳定及显式 gzip EOF/CRC 通过，临时完整 tar 已删除。见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-audit-window-manifest.json)，SHA256 `b59db323675aad0d0575068f3e2a7d40915af8bb29559a11e5ee6c11788a04df`。完整初次 archive v1 在提交前移到外部自有 evidence 保留，原 member/parts 不变；最终 v2 加入实际 HS 工具绑定和 v17 wrapper 失败、修正 UNRUN note 及收到的资源 review。归档内 note 是封存前快照，以上统计在封存后追加。OpenSpec strict 实际 RC0。
