# ABI11 整代 profile 与格式门独立复核

接受固定提交 `0216e4b19662f1d58dc1dc436ca4b7adfcca8788` 对[原 profile 项目](../../formal-profile-artifact-reconciliation/tasks.md) tasks 1.1/1.2 的限定交付：十一根 ABI11 整份投影与唯一 checked source 对账，五个源码修正均为原文件的机械 rustfmt 输出。**完整正式脚本仍返回 RC1，1.3、2.1、2.2 保持开放。** 本轮未确认新的实现缺陷，不另立重复项目。

## Task/spec 逐项检查

| 合同 | 固定修改与独立证据 | 验收结论 |
|---|---|---|
| 1.1 来源、原失败及输入冻结 | 最终642项before/after bytes、mode、SHA一致，逐路径与0216e4b1的Git blob/mode/bytes相符；记录中的运行HEAD为56911028、product base为bc06a948，不能仅按HEAD名称把WIP构建称为该提交构建 | 以全部642项字节对账确认最终运行输入命中后续固定产品提交；不是所有三轮共用不变源码的声明 |
| 1.2 D125两次producer与唯一checked source | 两份最终候选和固定Git source逐字相同，140799 bytes，SHA-256 `7b803fb1efa21ca959a67707e5a01241dc5687ddf470db6778e765caa9f668c6`；原参数/实际ELF/RC保全 | 接受整份重新生成及审阅，没有手填摘要、自动接受或另一profile |
| 1.2 权限、依赖、窗口与预算 | Root独立解析11个role、每根29个字段及ROOTS之外所有bytes；ABI10→最终ABI11只变55个既有字段，非ROOTS全等 | ABI revision与派生身份变化成立，原授权与资源字段不扩张 |
| 正式格式门及F1原判断 | Root实际运行5次固定rustfmt stdin检查，修前Git文件格式化结果逐字等于修后文件；五次RC0、stderr均空 | 确认五文件仅机械排版，包含必要public method签名折行；没有改predicate body、ABI或信任公钥值 |
| 1.3 完整正式门 | 第三轮原脚本14组结果共3666 passing executions、10 ignored，越过profile/cross/ELF/callgraph/stack/fmt后在debt拒绝；第一轮fmt及第二轮profile失败保留 | 三次均RC1，执行数不表示唯一函数数。原PID/Message808/800、raw HPA/GPA624/610仍阻塞，不能签收全门 |
| 1.3 raw签名及root semantics | 签名参数中虽有既有仓库外key路径，脚本在更早debt门已退出 | 未生成raw、未签名/回读；没有读取、重建或更换私钥 |
| 2.1 同源observer、新盘与重启 | 原实际formal boot/kernel/probe ELF已保存，root实际ELF可回读核身份 | 仅工件证据，未执行新QEMU；十一角色提交、PM-first、CryptoReady、healthy及mask2047仍待实际consumer |
| 2.2 持久prepare与清理 | 原OpenSpec strict/diff记录及专属Cargo清理收据保全 | 清理不代签RecoverOpen/Head/record及同盘幂等；原change仍开放，不折算C5用户激活 |

## 源码与工件边界

[D125构建顺序](../../../../docs/decisions/D125-machine-generation-manifest.md)要求root artifacts→checked policy→formal boot/kernel→signed bundle/raw。原 `verify-formal-abi.sh:427–474` 仍由十一实际ELF运行同一producer并以cmp精确比较，formal构建在比较之后；临时capture shim只复制被比较候选，再exec `/usr/bin/cmp`保留原argv/RC。原脚本、debt checker和baseline的固定Git字节均不变；不能用降低计数范围或改threshold替代真实C6/C7退役。

`build-c3-profile-source.rs:28–60` 仍从已有工件producer取根，调用C4 profile及原memory policy，再输出整份source。`system_root_package.rs:243–265` 的PackageRevision preimage包含ABI revision及完整ELF；RootImageBytes描述规范化加载字节，二者身份不同。当前投影是ABI11/C4十一根；M1 SYSTEM/normal 9/4、真实kernel批准值producer和普通SYSTEM启动继续原B1/F1，不由改名或沿用十一根代签。

Root的独立field parser核得：ABI10→ABI11每根恰好变`kernel_abi_revision`与plan/context/image/package四项摘要，共55；格式前后仅role6/9/10/11的plan/context/package三项摘要变动，共12。最终轮相对第二轮的642指纹之间只更新checked profile，从`782420f3…`到`7b803fb1…`；只有最终before/after642项保持全等，不能隐藏这次必要重同步。

Root另读回两代各11个实际ELF，按每个PT_LOAD的VA/memsz/flags/align及file payload逐项比较：十一根均相同，完整ELF仅raw-store/Identity/Credential/assembler四根变化。它与十一根RootImageBytes摘要不变的观察一致；没有推断完整ELF变化的单一编译器原因，也没有重新运行package semantic verifier或生产materializer。

最终另四份实际ELF为ordinary kernel1426040 bytes、formal HiveBase814696 bytes、formal kernel2443608 bytes、Native probe20880 bytes，全部ELF64 little-endian RISC-V，SHA及type见[独立清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/abi11-profile-20261006-manifest.json)。ordinary kernel与bc06a948独立构建的旧ELF身份不同，旧[可见性复验](20261006-f1-kernel-binary-visibility-review.md)仍限定原输入，不被这份新工件覆盖。

## 实际复核与证据

[固定实现归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/formal-profile-artifact-reconciliation/evidence/20261006-abi11-reprojection.tar.xz)为3671820 bytes，SHA-256 `6a3465a2d52864e884bb4a287ee3dfce55aac12459fd8fd073c021e48bd0cfd6`；67 regular members中manifest列出的66项均逐bytes/SHA回读。旧日志/ELF全部复用该归档，不重复保存约150MB日志或编译产物。642输入通过固定Git重建，外部registry/sysroot全字节未冻结，不声称hermetic构建。

[Root复核归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/abi11-profile-20261006.tar.gz)只保存独立库存、机械排版命令/结果、field比较、PT_LOAD比较、源码引用和验证脚本。Root本轮执行5条rustfmt，不重跑Cargo、cross、producer、正式脚本、签名或guest；实现方3666通过执行不记为Root新测试。两个早期只读scratch脚本错误分别是parser误排除生成代码的quoted panic字符串及缩进语法错误，均未修改产品、未接受结果；原错误记录保留，修正后的字节检查另存。

实现方只清理自有target，file bytes合计2011063589、分配1978356KiB；Root本轮没有Rust编译缓存或镜像副本。任务1.3、2.1、2.2不变，C7真实余债按原替代/删除闭环处理。当前C5仍没有真实登录、普通shell、Native应用及 `/app`、`/deps` 运行验收。
