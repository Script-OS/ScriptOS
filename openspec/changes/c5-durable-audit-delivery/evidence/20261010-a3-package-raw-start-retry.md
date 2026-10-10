# A3 d11：Package query Raw Start 的有限重试

## 原因与修改

Source59 / producer32 的114个公开事件绑定 exact 父 ContentRange query：revision `e7801ab34a126b2813ac8b5598d506b4c0dec0068a34fe47fadd45e9f815c9b2`、object0、offset0、length535。其前9个Raw调用成功并Close，第10个末次ReadRef Start返回规范`[10,0,0,0]`，没有Invocation，随后父Package返回Unavailable，Assembler声明Stage13/WrongState22。Root原解析实际RC0；该样本没有定位内核WouldBlock的具体原因，observer不直接记录descriptor Close。

修改仅在`package_raw::raw_query_call`的query预算分支。复用原`boot_invocation::StartRefused`，其规范拒绝只在owned descriptor Close成功后产生；最多shared原4次attempt，保持相同request和首次clamp的logical absolute end，每次Yield后Clock核同epoch及sample<end。原Ready前None、provider/terminal/unknown与Close错误路径保持。

每attempt在custody前预扣完整Raw Start及nested Block界。仅上述零效果WouldBlock释放未执行的Block预留、保留一次Start；成功Range按原完整backing total结算，其它失败全额保留。Ref界33/余量34的一拒绝一成功恰消耗34；余量33则第一次拒绝后剩32，在新Yield/Clock/custody前Capacity。原2048上限、共享4次Block尝试、ABI14、fixture和机器资源policy不变。

## 实际验证

- 完整system-services host60：实际RC0，355 passed / 0 failed / 0 ignored，保留真正执行的Cargo test binary。7个新增测试覆盖精确预算33/34、固定logical end、第四次成功及耗尽、无第五次/尾yield、expiry/epoch变化、descriptor Close、Yield错误/非规范、Clock错误、其它Start与已开始Wait/Invocation Close WouldBlock。完整backing≠copied、provider/protocol失败由既有测试及未改helper覆盖；本轮没有新增Take失败或非规范Start样本。
- 独立只读源码/测试核对PASS，5项输入两读稳定；Root完整物理核对。其早期“预扣四次Start”计划为UNRUN草案，未作为最终实装合同。
- 当前Source60 / producer33：635项源与host相等，仅2个Rust文件区别于Source59。原20次producer调用及17实际工件通过，13个Native root原批准Stack/SP门通过；Package128080/130800。kernel51、bootstrap、restore-prefix原0-frame及同图仅SIZE16负门、HS原门通过，上限未提高。
- 原strict SYSTEM9首次：实际RC0，436.932702292秒，21事件、roles1..8/11九个canonical Ready Success和额外restore/finish；GDB0、非timeout、输入事实前后相等。Root用同一真实machine manifest及原strict reducer复核，原driver字节未改。JSON输入前后序列化顺序不同，解析后的完整fact对象相等，未称文件字节相等。
- 全68个实际host依赖完整核字节/模式，复用原保留文件；保护产物稳定后移除本轮独占target，2713文件 / 1,600,238,709字节。外部100MiB Raw盘保留为完整hash引用，不复制进归档。

命令、真实工具RC/会话/终结chunk、固定源码、实际工件、原失败trace与当前首次门见[可移植验证记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261010-a3-package-raw-start-retry.json)及其manifest/archive。UNRUN归档候选选错旧HS19/旧review的行由Root在独立版本删除并绑定当前stack-v1；原候选保留。Root strict读回准备的list/dict及JSON顺序断言错误保留，原guest不受影响且未重跑。

## 验收范围

只关闭d11有限实现/host/原资源门。当前首次Ready通过不证明该轮实际遇到并恢复WouldBlock；没有执行同盘重启或真实Native容量拒绝、caller Buffer前后相等、随后同provider服务。完整A3、query memory2.2/2.3、F1/F2/M1与普通launch/login/shell/app/deps继续按原项实施。
