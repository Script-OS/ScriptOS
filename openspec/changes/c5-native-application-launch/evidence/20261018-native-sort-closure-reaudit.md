# 2026-10-18：Native sort 源码闭包重新审计

## 范围与不变量

独立子项`M1-NATIVE-SORT-CLOSURE-REAUDIT-01`，基底`40817d3d5b798e5d6e7b81f299079314bd6ea246`。此前完整producer v2的20个构建调用成功，最后13根Stack/SP门因Shared lib的旧源码指纹拒绝而整体失败。原v2失败保留；没有`completed.json`，不能称为栈超预算或完整输入已通过。

本片只改`formal-native-sort-bounds.py`的六行旧pin、两处新增completion模块pin与审计注释，并在其原unittest加入新模块内容/绑定漂移负控。不改Rust、ABI、机器信任、roster、容量、预算、sort算法、元素数量上限、递归descent或未知递归/indirect拒绝门。712公开输入（原producer710及这两个Python文件）在修改前登记，before119300B SHA256 `a832c69659c48c8505edb2fd0d1d5735a4a4eaf2cb9525f66c84bce0750bb7a3`；证据根`target/evidence/m1-20261018/native-sort-closure-reaudit-v1/`。

## 逐项旧像与语义复核

两张原map共71个repo声明、65个唯一文件，六行/五个文件漂移。五份expected SHA256均精确对应公开Git快照`b9196fef8cbe0161d8808a9a1981108e48736073`。Root逐项复核完整差异与相关调用，Luna独立核旧像定位；preimage receipt4166B SHA256 `5c9905d4070d444c40453f3b1aa1346939a9d25671306909bb64abc0adfaf5d5`。

| 源码 | 相对原pin的完整差异 | 对sort证明的影响 |
| --- | --- | --- |
| Shared lib（两张map） | 新增`pub mod completion_record` | 须纳入新模块全文件，不能只更新lib指纹 |
| Shared memory_service | C4 SystemMemory revision与opset后缀5→6 | 身份常量，不改1MiB Source上限、decoder、循环或调用 |
| Shared package_manifest | tests里的Native19→21 golden及旧19/20拒绝探针 | 生产parser、MAX_COUNTS、type/key/count均未变 |
| Shared system_boot | tests里的named Ready注释与digest | Audit生产容量2048及原guard未变 |
| Services assembly_runtime | test include增加原模块的package-verification cfg | 生产模块选择、完整checker与原caller未变 |

新增completion模块的生产体已读至Reader/Writer尾部：固定1280B编码，32附件槽、固定六项digest/count循环，没有sort、allocation或递归。其非core引用仅Kernel ABI数据类型及有限match的`HandleType::from_tag`；optional回调终止于固定Reader方法，不递归调用optional。没有新tuple sort能借用旧的元素上限。完整模块38474B SHA256 `5ae7166891554330d7f4fb9776ef1158ec30775f1d894f1bc4755c33bace17ab`在两张map登记，lib仍固定模块绑定。其他原pin与原审计值逐字相同。

原Package输入门保持：symbol与累计relocation各≤4096；两种version表各≤4096 headers及≤4096 auxiliaries，共≤16384；content mounts≤1+64；instances≤64、EntryContract slots≤32，provider/client≤2048；declaration order≤64。Audit在sort前拒绝records.len>2048。固定nightly的Rust pivot/unstable/quicksort三pin不变，quicksort的limit逐层递减且零层转非递归heapsort，原`2*bit_length(n)-1`含末层；median3递归每层除8，原bound不变。未增加任何sort类型/key/algorithm或递归例外。

## 验证与联合边界

最终712输入仅两个预定Python改变，710未改；source-final118354B SHA256 `92b36903f0e819c12fdde8fb955f344511c1c222a34256d7f6010a55da6793ff`。AST比较确认verifier除两个fingerprint Dict外完全相同，`sort_bound`/`audit_sort_bound`原样；原11个unittest方法AST全保留，新增一项在Native/Audit两个入口图各插入未审tuple sort和lib alias，四个负控均由共同base map拒绝。完整12项在固定nightly sysroot下通过。新map为73声明/66唯一文件，所有repo pin逐项精等。

fresh原完整producer v3使用新的checkout外output与Cargo目录，request238092B SHA256 `f0a067720271eec9e7ce3520ef3dff1a3000c7dbcfc11d61a9d9dfd462bb86ca`，额外冻结两Python。验收要求先由原完整20calls/13根Stack-SP门生成其自己的completed，再运行显式绑定该manifest/Source目录及request sequence的完整source-caller-host lib。

### 最终联合结果

v3原完整producer RC0，用时243.804s，710编译输入及712审计输入稳定。21份原receipt全部RC0（20个构建/producer调用及1个完整SP调用），17个实际binary共23737144B与各原receipt逐一匹配。原程序生成的completed118232B SHA256 `e402cfd7cfd602b52e1d80e7b54da6f7a6c720111b469c4ed0f761f04df54886`；外层receipt4155B SHA256 `ff2b99893e6d2190494e16e86feac44fd2fe7cb6e770608515251a25beaaa967`。output为`/Users/lordcasser/workspace/scriptos-artifacts/m1-native21-40817d3d-20261018-v3`。

原canonical proof的compile、projection及13根共15次执行全RC0，inputs_stable=true、result=PASS，未改原Native verifier函数。SYSTEM Package静态峰值127728B/有效限130800B，余量3072B；MM两侧112272/130800，SYSTEM Assembler117792/131072。这里只签原静态调用图/Stack-SP门，不相加为runtime或完整53资源门。

完整`source-caller-host` lib为1565通过、0失败、5原ignored、0过滤，harness346.60s；实际libtest70353872B SHA256 `285b238f708159c65349cb53f6e572199b7a25dd0c29f634c887d3db27fb970f`。与此前formal完整roster逐名/状态比较，原1560条全保留，另10个canonical caller用例全部通过，roster receipt2110B SHA256 `779395941168e6dba0a297d207f639ac92830bb0e9c089411171bf1320cb51a7`。这仍是原Noop publication的Source/ordinary auth夹具，不是actual PM-current联合执行。

先前packaging完整lib203通过/23原ignored的710份Rust/config输入与本v3完全相同；原旧Boot key拒绝负控及WIP中的失败历史保留。完整联合门现已补齐，允许独立关闭`M1-TEST-BOOT-SIGNER-REFRESH-01`和本sort审计前置；当前输入可供后继真实PM fixture使用。join15705B SHA256 `df26b1ff32f57d4933781f1269b0aba9b0db4ca66f1455547cf4e9669a576efc`绑定原receipt、17actual、完整caller、原packaging和负控，不拼称PM交付。

完整53资源门、actual PM-current/Prepared Permit真实移交、健康代主动progress、完整journal→exact ACK、Assembler持久消费、Guest、第7/8项及M1继续开放。仅原工具消费private/Source/raw；Root与review只读公开源码、ELF、request/receipt与日志。
