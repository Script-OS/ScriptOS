# `crates/mem` —— 无标准库分级页堆分配器

本 crate 为用户态系统服务与原生运行时提供零外部依赖（`#![no_std]`）的分级（Size-Class）内存分配器核心。它只管理调用方提供的虚拟地址区间（Arena）内的块分配与状态转换，不直接耦合微内核页表或 `hivebase` 物理账本。

## 核心设计

- **带外页描述符（Out-of-Band Metadata）**：
  `Heap::new` 与 `Heap::new_reserved` 接收数据 Arena 与独立的 `&mut [Page]` 控制数组。用户内存块前没有任何内联块头（Header），所有尺寸分级、分配位图、Owner 纪元与 Cookie 校验均存放在外部控制区，避免用户缓冲区溢出直接篡改分配器链表结构。
- **尺寸分级与大块连续分配**：
  每个 32KiB `Page` 同一时刻只服务单一 size class（共 23 级，`16B..32KiB`），超过单页上限的大对象分配连续页区间；释放后页面可重新分配给其他 size class 或大对象区间。
- **三链表回收模型**：
  区分当前分配链、本地延迟释放链（Local Deferred）与跨上下文原子待回收位图（Remote Pending），批量摊销初始化与回收开销。
- **两阶段按需提交与解提交支持**：
  通过提交位图（Commitment Bitmap）与 `prepare_allocation_commit` / `prepare_decommit` 状态机，支持上层运行时按需向 `service-mm` 申请映射新页或归还空闲整页。

## 宿主端测试

```bash
cargo test -p mem --release
```

单测覆盖越界/内部指针/重复释放拦截、链表编码损坏检测、三链表状态转换、64 页掩码边界以及 2000 步随机分配/释放影子账本对账。
