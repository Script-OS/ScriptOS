# RNG 首见序号恢复验收边界

## 源码与规范

最终entropy-core为79464字节，SHA-256
`cd69ecc0c928d4ba329427a4e15862281ecb1fa592cf9e2ddd877d28af8b710a`。
仅调整原Health::screen的两个首见分支及ProviderLost检查顺序，新增六项对抗测试。
RandomInterface v1.1 §7固定首见非零序号、provisional gap和确切相邻双批规则；
内核熵架构正文同步该规则，保留其他文档工作。driver及wire不变。

原driver在execute成功后递增sequence，commit_reply接受Success、DeadlineExceeded、Cancelled、
StaleHandle及AlreadyCompleted，其他结果fail-stop。完整源码核对确认这些分支不回滚sequence，
仅真实transport reset推进epoch。它们没有delivery证明；本次没有注入每个Guest ReplyCommit终态，
也不把单个终态当作实际丢失事件。

## Host

fresh完整entropy-core lib测试：nightly-2026-07-20，offline/locked，RC0，30通过、0失败、0 ignored，
2.21秒，646项输入前后稳定。新map canonical JSON SHA-256为
`d8744d28269e40b9a8221d0fe63f7d575abdbe2f4cf241ceb480465476c9d4ea`。

```sh
CARGO_HOME="$PWD/target/evidence/cargo-home-m1-20261010-v1" \
CARGO_TARGET_DIR="$PWD/target/evidence/rng-first-gap-host-v1/cargo-cache" \
CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUST_MIN_STACK=33554432 TMPDIR=/tmp \
rustup run nightly-2026-07-20 cargo test --offline --locked -p entropy-core \
  --lib --message-format=json -- --test-threads=2
```

实际ARM64 Mach-O测试二进制为1470656字节，SHA-256
`75522fb5b1f4a2e9fb1b1148b59d6cbe0ada0ce00e2ca00e4cc3ae1e03df4d97`；
收据SHA-256为`43fe5f5f372ebaf7508f554c5e10b0a85bfbc79680da66434747c14df7b06c4a`。
新增六项覆盖首次2→3、更高epoch4→5、首见gap健康失败保持quarantine、首见MAX拒绝回绕、
Lost后零元数据仍终态，以及普通零元数据拒绝；原24项全部执行并保留原replay/duplicate/回退/
健康筛选/输出和counter门。cargo fmt --check -p entropy-core及本change diff --check通过。

## Production 与 Guest

fresh Native62原完整签名producer RC0，194.29秒，646项输入前后稳定并与Host30逐项相同；
20项原producer call、39项post-ELF binding及17项实际编译产物全部读回。相对MM Host v3只改变
core这一项源码，旧Native61及旧Guest不签定新literal source map。

实际SYSTEM Entropy ELF为117624字节，SHA-256
`45bc077fb95e2e3d72bfcaed1ccbdaf2c89205d7e27f6f06c1761afd2e5e3a00`；
实际RawStore ELF仍为613920字节，SHA-256
`1c1aa930d180b91be5a8d7696855bb5687d51857dc0b0b634e6b718044522128`。
producer收据SHA-256为`3f15da79fe5231f46b1fb7760db2145a48a4d682e4a6f108f56a44bc4c771ed9`。
原Native13 Entry/stack proof PASS，实际proof收据SHA-256为
`5b311bbdd007d78cb34ab0d38cdc6f9b8a05e6efcc79e37becf5d5eeac556b3f`。

新SYSTEM/NORMAL kernel各51个原调用root、bootstrap、zero-frame restore前缀及SIZE16负向拒绝
均通过，HS原13项对抗门通过；没有改变预算。静态门收据SHA-256为
`09ab1ef45eb359b8fcba9f02d94fb9b16a433d5c73c7239851ae85d2077b603a`。
以上只签定production编译与资源门，不证明任何真实首项丢失事件。

目前没有独立Guest事件证明某次首项reply未观察或drop。Host恢复算法、driver源码顺序、provider
commit状态和backend计数都不能代签该事实；不归因普通启动、重启或C5/M1失败。

## 留存

新的小收据、源码摘要和测试二进制位于项目target/evidence/rng-first-gap-host-v1；
producer要求隔离输入和Cargo target，故Native62位于/tmp。终态编译cache在独立完整读回后清理，
不保存新的完整源码副本，不把编译缓存带入Git。
Host30的30859036字节自有编译缓存已在实现者和reviewer独立读回后清理，实际测试二进制保留。
