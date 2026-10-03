## Context

唯一字段解释来自 `shared::boot_memory_import`，`system_boot` 根据所选常量计算 package storage ceiling，HS、kernel encoder、MM parser 使用同一构建 feature。C3/C4 是不同工件的编译选择，没有双 revision runtime decoder、协商或 fallback。

## Decisions

1. 拟将现行格式说明明确分为 C3 v5（header/root=24/16）与 C4 v6（38/19），保留共用 record header 3、object/page/bulk payload 52/24/16。v6 header 新增14-word memory policy，root 新增三账 limits；digest domain 与 magic 必须跟随该 selected revision，不能沿用另一 profile。
2. 容量公式引用 shared 常量：C3 16/128/1024/128 的 root/object/page/bulk maxima 得 37,448 words /299,584 bytes；C4 page record ceiling 2048 得 65,158 words /521,264 bytes。C4 physical resident arena 2048 slots 与 VM leaf attachment ceiling 4096 属于两个约束；不能互相代替，也不能把 serialized maximum 当实际可同时承诺的 live pages。
3. actual stream words 决定 exact bytes 和向上对齐的 transport pages；semantic+transport 仍必须一起满足本代 physical resident 与独立 leaf 峰值。保留 tail-zero、reserved bits、cross-record consistency、SystemSecret 和 authority-free locator 约束。

## Validation

按 Git 基线与实际构建 features 核 writer/parser/HS/consumer 的共同常量。已有共享模块8项及 `mm_initial_handles_and_wired_import_capacity_are_exact` 已在 C4 host 配置执行；格式拒绝测试证明 selected parser 不接受另一 revision，不证明本轮构建或运行了 C3/HS/guest。同步后做严格 OpenSpec、链接与限定 diff；不生成新 ELF/raw 或读取签名私钥。
