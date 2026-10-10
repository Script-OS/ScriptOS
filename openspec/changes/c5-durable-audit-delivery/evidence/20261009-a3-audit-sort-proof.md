# A3 2.3e.1 — Audit 原排序资源证明

## 改动

旧 producer-v15、新 producer-v16 的原 Native VU/call-depth 门都因 `select_prefix` 的 `median3_rec` 未知递归 RC1。排序函数、Audit 入口、record 与 checkpoint 在两个编译闭包中逐字一致。这项预存证明债务单独提交，窗口实现归开放的 2.3d.5。

只为原 `[[u8; 656]]`、u64 key 与 exact `audit_persistence::select_prefix` closure增加递归界。656字节元素必须处于排序算法后的直接类型位置；未知元素/key/算法拒绝。原函数在排序前拒绝长度超过原2048条界的slice。原Rust ipnsort最多23个quicksort frame，pivot最多3层；原Rust三文件指纹、Package `sort_bound`函数字节、Package 4096/16384数量界、BLAKE3 17层、两AWK、Native shell函数及131072字节栈限额保持。

review找到初版名字绑定缺口：局部函数和常量声明哈希不能固定imports、模块/cfg选择。最终改为10个完整文件指纹：Audit persistence与system_boot整模块、shared/system-services两个lib、两crate Cargo及workspace Cargo、record/checkpoint/生产bin。alias、模块导出/#[path]、容量前cfg、Cargo crate identity或任何这些完整源码漂移均拒绝。

## 实际验收

| 真实执行 | 结果 |
|---|---|
| 旧15、新16，原guard | 各RC1，未知 `median3_rec`，输入稳定 |
| 旧15，最终完整namespace guard，原门 v4 | RC0，`_start` 24544 / 131072 |
| 新16，最终完整namespace guard，原门 v5 | RC0，`_start` 21840 / 131072 |
| 旧、新完整namespace的全部Python测试 | 各10 passed；真实alias/module/cfg/Cargo及长度/容量/record/入口漂移拒绝 |

e.1提交绑定已提交的旧模块完整指纹；旧门逐字复制v31证明源到外部namespace并以该guard实际验证。d.5的当前窗口将单独更新两个已理解的完整模块指纹；新16门用对应当前完整namespace验证。两配置只有persistence/system_boot两个指纹数据不同，guard算法和其余8文件完全相同；没有双版本白名单。两个guard Python文件在producer633编译清单之外，作为验证工具独立绑定。旧、新门各自绑定其完整633 source/compiler closure、实际ELF和全工具前后身份。

## 保留历史

两原失败、诊断手填界图、早期局部guard的有限通过、review P2及后续完整namespace修正分开保存。早期通过不作为最终证明。初版unit误向直接rustc传 `+toolchain`，保留7 passed/1 error及原字节；外部current-v2 runner错误假设guard属于编译清单，在开门前KeyError，原稿保留。历史4186字节test watcher由已留存5197字节后继删去后来第9test后重建，SHA精确匹配原收据，明确为reconstruction而非当时copy。

[归档分片及全部member校验清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261009-a3-audit-sort-proof-manifest.json)含原/新工具、实际门、失败历史、完整namespace、Root与独立回读报告。40MiB分片重组核全部member SHA-256及gzip EOF/CRC，临时完整压缩文件删除。原Package函数SHA-256为 `23be2a6b2836d29e738b4f897a89d747e1f0b737055f1e455bf5cdae94be1541`。

本片未修改运行期排序、spool或batch；窗口实现、MM生命周期、未来工作预约、维护净额度、压力暂停/恢复、SYSTEM9同盘重启及M1仍另验。
