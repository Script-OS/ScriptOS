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

pub mod archive;
pub mod backend;
pub mod blueprint_store;
pub mod chan_sync;
pub mod chunker;
pub mod dyn_pkg_store;
pub mod fs;
pub mod gc;
pub mod hash;
pub mod object;
pub mod oci_meta;
pub mod overlay;
pub mod policy_store;
pub mod segment;
pub mod store;
pub mod sync_meta;
pub mod sync_proto;

pub use archive::{
    export_archive, import_archive, ArchiveStats, ImportStats, ARCHIVE_MAGIC,
};
pub use backend::{BackendError, BackendStats, CompactSnapshot, MemBackend, StoreBackend};
pub use blueprint_store::{
    decode_blueprint, encode_blueprint, NextBootBlueprint, BLUEPRINT_HEADER_LEN, BLUEPRINT_MAGIC,
    BP_ALL_FLAGS, BP_FLAG_HAS_EXP, BP_FLAG_HAS_MAX_TTL, BP_FLAG_HAS_PACKAGES,
    BP_FLAG_HAS_USER_CAPS, MAX_BLUEPRINT_PACKAGES,
};
pub use chan_sync::{
    decode_advertisement, decode_want_list, encode_advertisement, encode_want_list, ChanFramer,
    ChanReassembler, CHAN_FRAME_MAGIC, CHAN_FRAME_MAX, CHAN_HEADER_LEN, CHAN_PAYLOAD_MAX,
    FLAG_FIRST, FLAG_LAST, MAX_SYNC_MESSAGE_BYTES, MSG_ACK, MSG_ADVERTISE, MSG_DELTA, MSG_ERR,
    MSG_WANT,
};
pub use chunker::{chunks, Chunks, CHUNK_AVG, CHUNK_MAX, CHUNK_MIN};
pub use fs::{
    virtual_ino, EntryKind, FsBackend, FsEntry, FsError, FsStore, MAX_FILE_BYTES, MAX_TREE_BYTES,
    TREE_MAGIC,
};
pub use gc::{
    collect_live_objects, collect_live_objects_with_mode, GcMode, GcStats, VolumeUsage,
};
pub use hash::Hash;
pub use object::{chunk_address, hash_for_kind, KIND_CHUNK, KIND_COMMIT, KIND_MANIFEST};
pub use overlay::{
    init_branch_from_template, InitMode, InitSummary, MergeConflict, OverlayDelta,
    WorkspaceOverlay, DEFAULT_SEED_PREFIX,
};
pub use dyn_pkg_store::{
    decode_dyn_packages, encode_dyn_packages, valid_dyn_pkg_flags, PersistedDynPackage,
    DYN_PKG_FLAGS_MASK, DYN_PKG_FLAG_QUARANTINED, DYN_PKG_FLAG_VERIFIED, DYN_PKG_MAGIC,
    MAX_DYN_NAME_LEN, MAX_DYN_PACKAGES, MAX_DYN_SOURCE_LEN, MAX_DYN_VERSION_LEN,
};
pub use oci_meta::{
    compute_oci_manifest_mac, has_oci_manifest_magic, parse_oci_manifest_chunk_hashes,
    OCI_EXTENT_WIRE_LEN, OCI_MANIFEST_HEADER_LEN, OCI_MANIFEST_MAC_DOMAIN, OCI_MANIFEST_MAGIC,
    OCI_MANIFEST_TAIL_MAC_LEN,
};
pub use policy_store::{
    decode_policy, encode_policy, is_valid_template_name, PersistedPolicy, PersistedTemplate,
    MAX_PERSISTED_TEMPLATES, MAX_TEMPLATE_NAME_LEN, POLICY_FORMAT_VERSION, POLICY_HEADER_LEN,
};
pub use segment::{
    RecordKind, RootHeader, MIN_ARENA_SECTORS, RECORD_BLUEPRINT, RECORD_DYN_PACKAGES, RECORD_POLICY,
};
pub use store::{
    is_valid_branch_name, is_valid_import_branch, is_valid_shadow_branch, BranchTip, Commit,
    CommitOutcome, Error, Error as StoreError, Repo, DEFAULT_BRANCH, MAX_BRANCH_NAME,
    SHADOW_PREFIX, TRASH_PREFIX,
};
pub use sync_meta::{is_private_pkg_path, normalize_marker_path, SyncClass, SyncMarkerMap};
pub use sync_proto::{
    adaptive_batch_bytes, apply_delta, build_advertisement, compute_want_list,
    compute_want_list_against_branch, encode_delta, SyncAdvertisement, SyncApplyStats,
    SyncProgress, BATCH_HIGH_BYTES, BATCH_LOW_BYTES, BATCH_MID_BYTES, DELTA_MAGIC,
};
