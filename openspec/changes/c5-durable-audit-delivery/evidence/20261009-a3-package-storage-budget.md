# A3 2.3d.3：Package 累计存储调用预算

一次 Ready 后的 Package range query 共用现存 counter 与 absolute deadline，计费单位改为 Raw Start 加其 nested Block Start 上界。DescribeSession 扣1，ReadRef 扣33，Range 在任何新 Clock/Snapshot/Start 前按最大256 KiB backing object 预扣325。余额不足直接拒绝。只有原 typed canonical Success、完整 ObjectID 验证所得 total 和两次 custody close 全部成功后，Range 才按完整 backing total 结算；小对象或空对象扣73，退252。requested/copied range 的长度不减 whole payload 工作，失败及未知效果不退款。

复用原 shared tree path8页、Block尝试4次和4 KiB页界，不新增wire、缓存或parent。原mapping数量预检仍只是必要Raw-call下界。Ready域改为C4 v8/M1 v9以标识新计费维度，额度保持2048；原 Native/current trust、provenance、完整mapping、尾Ref、late Buffer校验及成功后copyout保持。

## 实际验收

- 四个完整 host-v29 套件：services318、shared614、kernel1250、packaging419，合计2601 passed/0 failed/30 ignored，66 suites/64个实际ARM64 Mach-O binary，共248736360B。Root逐项核对Cargo artifact、stderr Running、保留binary与收据；633源before/after/frozen/current/producer-v14完全一致。
- 五项新增测试实际调用生产预算/helper，覆盖256 KiB backing与1-byte copy、空对象最小页、连续费用与末尾Ref、同一outer deadline、余额拒绝前零Clock/Snapshot/Start、provider/noncanonical/custody失败无退款。原完整query与拒绝/staging测试同suite通过。Fake执行原Raw Snapshot/Start/Wait/TakeResult/两close，未执行nested Block；四次Block界来自已交付2.3d.2与原shared合同。
- Ready后的服务查询从runtime进入同一个budgeted read；record fill、全部object/provenance mapping及末尾Ref共用该counter。原boot_invocation、runtime和bin入口逐字不变。v27→v29只有四个产品文件变化；独立源码库存与Root完整diff核对封存。pre-Ready history/recovery不属于这条预算路径。
- 原producer-v14实际20调用RC0、17输出、7个唯一compiler include冻结。新Package原VU/call-depth门126976/131072，kernel原51 runtime roots全过，bootstrap64272/65536、generation exit236720/507904；HS原门123552/131072。原函数、AWK、sort guard、预算不变。未运行完整formal ABI门。
- 实际source bundle的Package role8/ROOT_7/mapping3仍是16页RW/NX zeroed private窗口；producer13→14页用量不变。原startup必要界为virtual713/preserve639/resident711，均不超过root1024；workspace原4096/2560/2560保持。此投影不证明runtime峰值或全局审计窗口余量。
- Native14冻结后清理1597973337B，17输出及protected firmware哈希前后不变；当时清理后可用73259249664B。外部compiler/tool/rlib及私钥字节不归档。

host-v28服务318通过；shared613通过/1失败，原named Ready聚合摘要仍钉住Package v6。该轮独立Package canonical preimage测试已通过。v29更新聚合pin到Package v8对应值，并只格式化四个owned产品文件；v28完整633源、原binary和失败收据保留。固定nightly缺rustfmt的RC127与后续Homebrew rustfmt执行另记，未冒充产品构建失败。Root adoption-v1漏计一处参数换行而在离线source-delta断言失败，v2按实际三个v28→v29 delta核验；旧脚本/失败说明保留。初版只读库存错误描述partial Range可能少读payload，修正版本绑定原whole-record verifier；旧版本仅作历史，不用于验收。初版归档候选又把旧host-v14快照误当成新producer14源码，被Root拒绝；最终按actual completed/retained里的633 source_inputs绑定host29，无所谓26个替换。最终归档独立引用已提交D2 manifest，并排除候选残留的旧host14 toolchain标签。

同目录manifest与连续part封存实际host/source/producer、原gate图/日志、Root采用/页投影/清理收据及只读库存。成员类型、mode、长度、SHA、连续stream重接与源稳定性逐项核验。旧v27源码引用已提交2.3d.2归档，不重复其633个blob。host summary当时的pending native字段由已完成producer14收据覆盖，历史不回写。新strict SYSTEM9运行另记，未纳入本片验收。

本片只关闭Package Ready后只读query的累计Raw/Block工作界。合法1 MiB closure仍可能超过该独立2048界而拒绝；不能据此声明所有合法closure均支持。MM工作、pre-Ready recovery、DescribeCapacity扫描、Raw写plan整段预算、普通高低水位、维护/终止预留、跨层早期Pending窗口安全、满盘及normal/SYSTEM持续净额度仍开放；A3整体和M1未完成。
