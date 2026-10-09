# 1.2a：唯一 MM stream 的固定 query 期限

## 实施边界

原Package的授权range read closure于完整验证前绑定收到的absolute end，`read_package_range_with`返回且局部临时对象已Drop后清除；sole Entry callback仍由原PackageAllocator持有NativeHeap。绑定/清除失败保持原Heap fail-stop，不把pending/unknown释放为可复用状态。调用者Buffer的private staging、完整验证、末次Ref对账和late Describe继续沿原路径。

AnonymousMemory只增加可选外层期限，初始None保持Ready前bootstrap machine policy。idle才可绑定/清除，已绑定Some不得直接替换。每次Clock核相同epoch；Snapshot/Start/Wait业务deadline不超过原attempt与固定end。Cancel/reap仅收束原Invocation/request，后续Clock上限固定为outer end加原reap_ticks，饱和加法不越过u64上限；到期不再重放业务请求。到期/错epoch保留原pending request、句柄及backing quarantine，不能据此确定MM效果、回退或开启更高request。

## 实际 host 与 RV64

| 检查 | 实际结果 |
|---|---|
| runtime-native完整host suite | 46 passed / 0 failed / 0 ignored |
| services完整host suite | 336 passed / 0 failed / 0 ignored |
| 新边界 | 4 memory + 1 heap，全部实际通过 |
| 原producer | 20 calls / 17 artifacts，RC0，166.230秒 |
| 原Native Stack/SP门 | SYSTEM9/NORMAL4全部13根PASS，上限不变 |
| 原kernel51/bootstrap/restore-prefix/HS | PASS；restore-prefix SIZE16负控RC1 |

五个边界覆盖跨已完成请求复用固定end、pending禁止清除/重绑、到期/错epoch在Clock停止、固定reap cap与同request custody、closed Provider Pending在end后不能重放，以及到期时保留heap已准备Commit且不Start。FakeMM仍解码实际TrapCall并编码canonical reply，heap使用真实映射arena。它们不替代Native provider的容量回退证据。

当前634项生产源恰有六Rust文件不同于producer23，全部与host43/producer24 before-after一致。source.bin SHA256为 `2b1b83c21553f0bc3df276f0afabb9a3e6f523b972a710ba39a7297017fff658`；原sort checker SHA256 `d1386d9796e5e2646d4c62b7975aeb213481078d34a6f17b712f4edd14e0ec1f`保持。实际Package栈126896/130800，SYSTEM/NORMAL Assembler分别29792/131072、29808/131072；kernel最大236720/507904、bootstrap64272/65536、restore-prefix0、HS123552/131072。没有提高资源上限。

独立host读回核两actual cargo binaries、五个测试日志、六项源差异和接线顺序；report30665字节、SHA256 `50aebc5bf14914115fbc6fde4d703f2cab95286447387b51e6d3930dd18b6ea1`。Root完整报告/事实物理读回PASS。`receive_and_serve`仅在scriptos目标编译，host未执行该生产包装器；实际RV64 producer已编译该接点，本片未执行guest query。wrapper运行及真实Native容量恢复仍由2.2–2.3验收。

Root保留当前所有原ELF、dep-info、generated include、静态门和日志，再逐字匹配68个实际host依赖库102154173字节至原确切复用成员，0个新库payload。原固件及受保护输入稳定后，仅清理独占Native24 target：1598940043字节/2713文件；清理后可用48857063424字节。host缓存保留复用，R/target、历史证据和其他agent的目录未清理。

## 取消与开放项

原13项源码只读核对表明Package policy Own/maxdepth0，query Reply只获USE；MM decoder及正式provider拒绝delegated或origin/current_sender错配。通用parent Start需要DELEGATE并继承父origin/charge owner/预算，不是当前Own heap调用的透明取消接点。原Inventory的Package/memory旧源按source-current-v42历史固定，不能套到本轮六项新源。

只关闭1.2a期限实施。1.2b外层query在end之前取消对新MM准入仍未接通；整体1.2、容量拒绝/terminal rollback/同provider后续服务、caller Buffer不变的Native证据、2.1–2.3及完整F1/M1继续开放。deadline或late Describe不能代签取消准入；不引入新allocator/journal或改变charge owner。

## 封存与独立读回

实际Root seal RC0：单一gzip流32950233字节，SHA256 `05874df81a53275a4c30637918ad29955b5364efc7e87ee3a1198ef5bb364edb`；472 regular members，tar展开245186560字节。完整EOF/CRC与每项路径、大小、SHA256、mode核验通过。六项新源payload加628项确切已提交成员引用；68库和固件复用原映射，18个外部manifest/parts逐字核验。封存前note/tasks/design/memory-service作为历史snapshot保存在archive，正文此段为封存后的结果。

Luna独立全stream读回PASS；review agent v82完成source43/host43/producer24/static gates，v83完成当前archive全stream与463 origins、634源和复用映射读回。Root分别完整物理核报告、reader及其固定输入；v82/v83实际读回RC0，Luna已报告文件事实再次逐字核验。review agent按其过滤规则只全读66个库，另两个只核映射；Root原adoption和Luna实际全读68个库，不以review agent过滤记录代签全读。三个独立报告、reader、Root物理receipt及实际seal receipt完整写入同目录verification sidecar，便于离开本地target后审计。

本提交只完成1.2a固定期限切片；整体1.2、1.2b和2.1–2.3继续OPEN。没有当前制品的guest query、容量恢复或同盘重启成功证据。
