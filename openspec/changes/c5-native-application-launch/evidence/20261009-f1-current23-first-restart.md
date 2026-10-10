# F1 当前 producer23 首次启动与重启检查点

## 原严格门

当前634项生产源与实际 producer23 同源，source.bin SHA256 为 `8221a6e44fd5408038152470becfab9109acc59d6937847ea8227ee50ffa006c`。d10 的6项新源及628项确切复用源、实际20-call producer/17产物、原13根Native栈门和kernel/bootstrap/restore-prefix/HS门由[已提交d10记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-heap-terminal-close-manifest.json)固定。本检查点复用该闭包，不复制旧源码或host库。

| 原严格 SYSTEM9 门 | 首次 | 同盘重启 |
|---|---:|---:|
| 实际结果 / GDB / outer RC | PASS / 0 / 0 | FAIL / 1 / 1 |
| 内层耗时 | 866.340秒 | 299.631秒 |
| 事件数 / 成功 Ready | 21 / 9 | 16 / 7 |
| 超时 / 输入稳定 | 否 / 是 | 否 / 是 |

首次沿原observer/reducer到达额外restore与finish；停止父目录12文件完整。mandatory首次receipt pin为 `0cb852a053ef31fee529583e49ea5af392f344abba1e02b1ec053a29484e1766`，停止盘100663296字节、SHA256 `13f31b5b21bcc6fda6baeee062cedff40db260db3e73cc8d26b9cf918b35040c`。重启使用该原盘的独立复制；失败不是超时。原1800秒门、observer、strict reducer和资源上限均保持。Root实际调用原 `validate_restart` 与完整父目录snapshot gate通过，另由v80独立核验首次和重启的完整输入/事件/退出事实。

producer19的历史首次/重启PASS及2.1.2r门实现仍按原记录保存；它不代表当前producer23重启通过。当前重启失败继续作为开放验收处理。

## 公开失败 wire 诊断

在另一次同父盘诊断中，仅于原ReadyFailed拒绝点读取公开NativeTrapFrame的a7/a0..a6/sepc，然后执行原失败停止；不读取MM私有Rust布局。实际RC1、GDB1、非超时、输入稳定，耗时299.665秒。原严格重启FAIL记录保持。

观察到kernel call=2，words=`[4,14,16273621518450246565,6068700693649744965,17482035162337536024,17348533991978358492,0]`，frame=1258892904，sepc=2697235878。摘要为 `a54361b88c84d7e145e428a5205b38541868043a5baa9cf2dcd6a8cdbf5fc2f0`。复用原固定decoder实际RC0：572个固定域候选中唯一匹配 `(stage=9,status=14,exhaustion=Some(5),step=Some(3),phase=Some(6))`。当前Package失败摘要算法源逐字未变；本轮实际Package ELF为380144字节、SHA256 `24625978b1faac26525b579517e0a9d2ca5599ac193071a36b9264e230738fef`，与producer23 build receipt固定。旧v22的MM源不作为当前解码依据。

该元组只证明摘要输入。尚未观察实际MM provider reply、Close成功或唯一分配调用点，不能据此声明d10修复因果、d9恢复、Native内存恢复或当前严格重启PASS。

## 有限封存

封存成员包含三轮各12文件的原guest目录、原runner与实际退出日志、首次父准入reader/result、新wire decoder实际replay，以及v80 report/reader与Root物理读回。原d10及五份依赖manifest/分片共18项仅固定确切引用，不重新打包库或源码。原UNRUN候选保留；Root v2补显式gzip EOF/CRC核对和实际结果状态，再封存一个gzip/tar流并按不超过40MiB分片，读回完整成员后清理临时完整tar。

只记录当前F1检查点；2.1.2、query-memory-lifecycle、A3动态压力/恢复、普通MM Prepared/Start、NORMAL及完整M1继续开放。

## 实际封存与读回结果

Root v3实际RC0；78个regular成员、单gzip流15069919字节，part SHA256 `8f19f2c97de861104b3dbd7f39885acdef787077806dc72e99ad47b09e0f7333`，manifest SHA256 `aa77d086fbf0ec9ff274ec4a86c2b389e7f33eb02a02ffb13cd51873473cf93d`。前后原父准入与634源核对稳定，临时完整tar/gzip已删除。v2因候选清单三条相同outer path重复而在创建archive前拒绝；其原件随v3保存，未改生产或guest。

独立全stream/CRC/78成员与18引用读回PASS；report10657字节、SHA256 `803d808dd2eb6bd964010313ff38b7b961edd2d4fa2fcb4af0824cfa3b4b3e98`。Root完整report事实物理读回PASS；完整reader/report/执行收据保存在[验收记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261009-f1-current23-first-restart-verification.json)。archive中的本说明为封存前3328字节版本；本段为后附结果，不改旧封存身份。v80在包内按历史固定bytes读取，不把其旧文档事实套到改后的当前R。
