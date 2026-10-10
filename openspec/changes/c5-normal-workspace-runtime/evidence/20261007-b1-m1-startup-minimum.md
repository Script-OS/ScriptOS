# B1 启动资源的必要需求下界

2026-10-07，父提交 `b8407eab3156d66cf6d94ddbb2e921fc414a0400`。仅关闭原 `2.3-resource-startup-minimum`，完整 `2.3-resource-startup` 与 B1/M1 保持开放。

## 实现

原 approved M1 source encoder 在核 plan/image、Entry、context、handles 与机器批准字段后，按受检本地 roster 的 SYSTEM Package/Assembler 语义角色核其真实 typed provisioning。角色不是 QEMU role ID 或 caller 给出的 ordinal。Package/Assembler 错误 Entry 或缺失 selector 不能取得此计算；NORMAL Assembler 的 exports/Entry 合同仍需原 producer 交付。

保留原静态 plan 三维计量，并加入必需启动下界：Package 同时持有 Catalog、156000B winner record、65536B mapping scratch。引用原 `mem::PAGE`/`MAX_CLASS`，后两块 large span 不能共享 Catalog 小对象页；146B Catalog 至少提交5个64KiB allocator页，即80个4KiB Preserve/Resident页；codec最大154532B Catalog需112页。Package虚拟arena仍为原2MiB/512页，其原值改由Entry和encoder共用 `PACKAGE_HEAP_ARENA_BYTES`，未扩大容量。

Assembler 原恢复分配始终覆盖完整 previous-Head codec `MAX_BYTES=154660`，包括header，不按当前Catalog裁小。其3个allocator页占48个MM页，加入虚拟/Preserve/Resident下界。Package dealloc不Decommit，故这些backing仍与Assembler临时heap同时存在。Assembler只在原exact Decommit/Release后退款；本片不预先扣减该需求。原每根上限与workspace实际需求逐维checked相加；不合计child ceilings，不改变MM Commit、resident owner、退款、Ready或wire。

这只是必须需求的拒绝门。下界内的接受不证明验证器隐含分配、全部root峰值、MM import107页的close/fence/scrub/recycle、resident arena、物理frame/静态image、两个VM或ordinary app余量。没有实现唯一NORMAL4/完整producer、跨机exports、Native ingress或guest。

## 固定控制

最终canonical有限SYSTEM9 source用真实typed Package/Assembler selectors；其它根、kernel ELF和grant/Ready仍是明确合成fixture，不冒称九根实际启动。两种Catalog长度146/154532覆盖static-only拒绝、必要下界接受、Package/Assembler各三维少1拒绝、workspace各维少1拒绝、重叠child ceilings接受。

最终单因子反例只删除原validator的startup floor调用，helper、cfg(test)与其余656输入相同：实际test返回RC101，static-only观察为 `Ok(())` 而预期 `ApprovalMismatch`。finally逐字恢复；最终保全green executable同一exact用例RC0。早期red-v1是E0282 closure类型诊断，没有可执行文件，不计因果；red-v2是真正旧逻辑反例，但最终配对以final-red/full为准。一次copyfile未保存执行权限，在child开始前被OS拒绝，恢复权限不改bytes；该诊断与成功重跑分开保留。

| 最终制品 | bytes | SHA-256 |
| --- | ---: | --- |
| `startup-minimum-final-full-v1` | 10353768 | `43363a292624159a2a700f7948b10f1da1e3722b10a04db93816b98587dc0731` |
| `startup-minimum-final-red-v1` | 10350808 | `98737e295fbd2ea9f65e784961aaca03eadea07308b57fdcec81ae8a6c1f83fd` |
| `startup-minimum-native-c4-v1` | 363816 | `9a4ec4e526e81cb617820df82655fca822f3178357b7d2bd60679ffe48daa76c` |
| `startup-minimum-native-m1-v1` | 363952 | `e51adc48267a495d7ee5eef2aafd04d821c062bee8b341713fa28bee1ad1a2bf` |

full/red的656输入manifest分别为 `3a4ad8154138c2ad3bf910d95dd9355fd9bd9b937301cd6dc26d79fd6f57dbfd` / `0aad6f79176e6f449e7caeb8fac1eae0e8ee3f6178751c4a6226b91db88f7e2b`；只有 `m1_boot_source.rs` 的调用差异，cfg(test)逐字相同。host stable1.98.1，locked/offline，jobs2/incremental0，所有仓库输入在各次Cargo前后相同。最终exact/projection/actual-producer由已绑定最终full executable执行，未把旧target的后来覆盖文件当该binary。

## 完整套件与新实际Package

packaging最终 **164 passed / 4 failed / 16 ignored**；还原本片五个产品文件至父提交的基线为 **163 / 同4 failed / 16 ignored**，四个同名失败由 `baseline-suite-comparison.json` 列明。未宣称full pass。现有consumer/provider manifest的ABI12和旧package identity golden造成baseline拒绝；沿原F1单独记录/重建，不放宽exact13或混入本片。

原canonical Native Package recipe以nightly-2026-07-20构建两份新ELF，实际Cargo `fresh=false`、RC0。C4和M1均要求ABI13；原ignored actual Package producer显式exact执行 **1 passed**，完成metadata/profile漂移与配置互拒、完整artifact生成并导出。编译Profile由原emitter和公开非ordinal fixture产生（Raw77/Audit83/Package19/Assembler41），不是唯一机器provisioning批准。两份新实际plan均6 mappings、179 virtual /111 Preserve /177 Resident页；146B Catalog的必要下界为691/191/257，原256页resident不足。这是当前ABI13的单根实际工件投影，未重用历史九根ABI12数字来冒充新SYSTEM9。

## 证据范围与磁盘

归档保留所有控制/诊断、实际host/native可执行文件、各次冻结输入、原generated profile、12份实际Package outputs、脚本及raw Cargo metadata。585份`.d`/fingerprint/generated记录、1217项依赖内容/摘要为本片target的联合快照，不是逐process read trace；external只存hash。两项已由原测试删除的nested临时源码及两项relative token未能恢复，4条missing明确保留，未声称hermetic或完整保全那些nested smoke输入。

只对immutable evidence source做4205个hardlink，避免156512606B逻辑重复；未hardlink活产品或Cargo target。完成archive逐member回读后，只清理本片独占Cargo target，foreign工作树与review目录保留。

本片OpenSpec strict、限定rustfmt/diff与archive检查结果在最终收据中。

最终[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-startup-minimum.tar.xz)：12962208B，SHA-256 `49fe38a428d34d73ff8e32c3e69c54fc4cdaa036c1f54038417ae37d8ac25140`；5691 indexed payloads、4205 standard content hardlinks，所有member逐字节hash相等。payload index SHA `8e47e8c5afe0dbf8558e439f028f755382e25be86bdc1afd7d43492da65479c2`。前置archive已验证后清理本片964个Cargo files、419767218 logical B，最终archive包含cleanup receipt。首次cleanup guard因macOS `/tmp`→`/private/tmp`别名在任何删除前拒绝；显式核原父目录和独占子路径后才删除。

限定rustfmt、diff及OpenSpec strict均RC0。独立review实际执行2green+1final-red、4baseline/同4final既有失败，再用两actual ELF执行原Package producer1pass且12 outputs逐字一致；接受本必要下界checkpoint，完整资源任务不关。独立收据SHA `c3a115168d8ef280ba65cf36a095c6efc374dd437727977b3312b4e6cf5bd9d7` / `518da45c8842d11082ed76e6a721bf164d99fa37011df7ddeb18885c71f175a4`。
