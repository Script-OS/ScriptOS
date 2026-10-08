# 2026-10-08 validation

原 host Cargo `cargo test -p packaging --lib raw_store_image::tests --offline --locked`：7 passed / 0 failed。独立 target 为 `/tmp/scriptos-root-f1-host-target-20261008`；未运行 guest、未启动第二 Cargo、未清理其他 target。

新 mount 测试从实际文件重读 Open anchor、Object tree、每个 domain 的 internal claim 和 business Ref；错误 domain 的 Ref key 查找返回 TreeLookupNotFound。preflight 测试确认跨域重复 payload 与跨域 Ref target 在创建输出前拒绝。原 allocation fanout、geometry、formatter、publish-indeterminate 测试全部通过。

日志 `/tmp/scriptos-root-f1-host-raw-seed-test.log`，4105 bytes，SHA-256 `62c4997ea53be1d41d137eb971b223309cec3cc4f1028be7502b313b4a0321e8`。此 host receipt 只覆盖 fresh offline RawStore authoring，不证明 source consumer 或普通 SYSTEM/NORMAL Ready。
