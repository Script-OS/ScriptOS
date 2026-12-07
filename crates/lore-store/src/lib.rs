//! `lore-store` —— lore 语义子集库（D35 修订 + E2a）。
//!
//! 系统内存储原语的 no_std + alloc 实现，语义规格 = E1 四条验证
//! （内容寻址去重 / 修订链 / 分支独立 / 检出）+ 分块去重：
//!
//! - **内容寻址**：blake3 哈希 + 域分离前缀，三种寻址对象（Chunk / Manifest / Commit），
//!   同内容同地址；
//! - **分块去重**：自研 FastCDC 分块器（gear 滚动哈希，min/avg/max 语义，见 [`chunker`]）；
//!   对象存储按块地址去重（后端 `put` 返回是否新写入，stats 含去重计数）；
//! - **存储后端**：[`StoreBackend`] 提供对象访问和分支发布接口。[`MemBackend`] 用于内存仓库，
//!   [`segment::SegmentBackend`] 通过 512 字节扇区持久保存对象、分支和包选择；
//! - **不可变修订链**：[`Commit`]（parents/tree/seq；seq 为链元数据不参与寻址）；
//! - **轻量分支**：分支名 → revision 指针，create/switch，各自提交互不影响；
//! - **检出**：[`Repo::checkout`] 物化内容并逐对象校验读回哈希（块级 + manifest 级 + commit 级）。
//!
//! 不 vendor/不提取 lore 代码；依赖仅 blake3。本 crate 不依赖 std/tokio/async。

#![no_std]

extern crate alloc;

pub mod backend;
pub mod chunker;
pub mod fs;
pub mod hash;
pub mod object;
pub mod overlay;
pub mod segment;
pub mod store;

pub use backend::{BackendError, BackendStats, MemBackend, StoreBackend};
pub use chunker::{chunks, Chunks, CHUNK_AVG, CHUNK_MAX, CHUNK_MIN};
pub use fs::{
    virtual_ino, EntryKind, FsBackend, FsEntry, FsError, FsStore, MAX_TREE_BYTES, TREE_MAGIC,
};
pub use hash::Hash;
pub use object::chunk_address;
pub use overlay::{MergeConflict, OverlayDelta, WorkspaceOverlay};
pub use store::{BranchTip, Commit, CommitOutcome, Error, Repo, DEFAULT_BRANCH};
