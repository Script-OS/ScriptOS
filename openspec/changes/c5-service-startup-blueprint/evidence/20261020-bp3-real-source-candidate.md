# BP3 真实 SYSTEM source 与 catalog 候选

以 generation 6 完整 producer 留下的两个真实签名普通包为输入，复用现有 dependency、state、namespace、initial capability、deployment、selection import、Native load-plan 与 catalog 检查器。组合只含本地 SYSTEM 的 `service-loader` 和 `ready-reporter` 两个实例，Action 为字节序的 `loader`、`ready-reporter`；无内容/服务依赖、状态或外部视图。`derive-service-inputs` 仅输出候选字节，不授予机器启动权限。

候选目录 `/tmp/scriptos-m1-real-source-candidate-derived`：`ordinary-source.bin` 1316 bytes，SHA-256 `3a27514558152a12fca6c49a477784df6ad73a32a15639f25587a9c5f0266d0b`；`ordinary-selection.bin` 496 bytes，SHA-256 `137b56e3f029d049a9bdfe3833ae1f0a99e7e79c5e9b78f913d9c36403dc5350`；`bootstrap-catalog.bin` 256 bytes，SHA-256 `0aae873dc4df15013e10ccdf010a35e88080afed21b26c09f59896c0e7552c8f`。对应 source Action ObjectId `033528ace21808a3cecfd883ba7de8ec98454864518df1406656ffb1691ad68a`，完整 SOSNSEL2 ObjectId `582e11701cdcb143624ce80f4a5d8540453ff1db7e99255dc1e5feda347a1e18`；catalog ObjectId `8dcd7baebeec4a92a21c9c1cd7e6b0d4232cc545ff7984b6c3bf1de2d59d565f`、commitment `0ea23e9923e6b45d2d32062f5d1c1d7874efed8c6e4ebf8533587e61d4c68b5e`。

此时机器常量仍指向旧 fixture。后续独立批准必须固定这些完整值并在 root-profile、post-ELF、RawStore provision 前逐次比较原候选；不能把从 Package Store 读到的值反过来当机器信任根。初始 Blueprint 与 Guest 启动还未执行。

对抗性复验：重新导出四份文件逐字相同；互换 loader/reporter 包时因显式 EntryContract ID 拒绝；改动 ready reporter provenance 签名字节时由原签名校验拒绝。
