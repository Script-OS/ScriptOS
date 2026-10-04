//! FsBackend（Task FS-1，D51/D52）：lorefs——目录树 ↔ lore 对象映射。
//!
//! 模型（D51 方案 C 的 lorefs 后端语义）：
//! - **根树 = 分支 tip**：`/` 挂载 = lore 仓库当前分支上的最新**树提交**。
//!   树提交 = 以规范化序列化字节为内容的普通内容提交（切块 → manifest →
//!   commit，复用 [`crate::store::Repo`] 全套内容寻址/去重/父链机制）——
//!   与其它 blob 提交（装配图、包内容等）共存于同一分支链，bootstrap /
//!   rollback 沿分支历史**跳过非树提交**（TREE_MAGIC 判别）定位 FS 根。
//! - **树序列化（canonical）**：条目按 path 字节序排序；同树 → 同字节 →
//!   同地址。每条 = path 长 + kind + reserved + object 32B + **size u64**
//!   + **mtime u64（reserved=1）** + path。`reserved=0` = CLOCK-1 及更早
//!   （无 mtime 字段，STAT 报 0）。STAT 读树上 size/mtime，不 checkout。
//!   编辑 = 重建序列化 → 新 tip。
//! - **CoW 形态（如实披露）**：每次树编辑提交整棵树的序列化字节；
//!   FastCDC 内容定义切块使未变化区域的块字节与前一提交相同 → 后端按块
//!   地址去重（实测见 tests/fs_semantics.rs：重写同内容零新增内容对象；
//!   编辑单文件仅新增变化块 + 新 manifest + 新 commit）。这是**块级 CoW**，
//!   不是 per-directory tree 对象的部分重建——POC 规模（条目数 ~几十）
//!   下对象数与部分重建等价，且免去 vfs 侧树对象读路径（store 协议零新增
//!   命令）。升级路径（trigger = 大树/深路径使整树序列化提交成为瓶颈）：
//!   按 FastCDC 边界切分序列化区段或引入 per-directory tree 对象。
//! - **文件 = chunk 内容对象**：文件内容经内容提交存储（manifest 指向
//!   chunk 链，底层块/清单按内容寻址去重——同字节重写零新增底层对象，
//!   stats 证据）；树条目以 32B **内容提交地址**为句柄（IPC 数据面形态：
//!   store 协议只回写修订地址，内容地址不经协议可见——同内容重写产生
//!   新句柄对象 + 新树块，如实计入提交形态）。
//! - **快照/回滚 = 分支操作（与既有 snapshot/rollback 同源）**：
//!   snapshot = 分支 create + switch；rollback = 分支 switch + 根树恢复。
//! - **虚拟 ino（FS-LORE Dual）**：POSIX 门面用 [`virtual_ino`]。不落树。
//!   后路 trigger（大树 / 硬链 / dataset）再引入 per-dir Merkle 或持久 ino，
//!   **本模块不实现**。
//!
//! 后端接入面 = [`FsStore`]（内容提交/检出/分支操作的最小语义集）：
//! host 测试以 `FsStore for Repo<MemBackend>` 走真实 E2a 语义；系统内
//! service-vfs 以 IPC 实现（store 协议既有命令，D36 数据面），后端单一
//! 所有者 = store 不变。

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::backend::StoreBackend;
use crate::hash::Hash;
use crate::store::{Error, Repo};

/// 树序列化魔数（"LFST"）——区分树提交与其它 blob 提交（bootstrap 判别）。
pub const TREE_MAGIC: u32 = 0x5453_464C;
/// 树序列化默认上限（字节）——结构化 NoSpace 边界（树无界 = 静默 OOM 禁止）。
pub const MAX_TREE_BYTES: usize = 64 * 1024;
/// bootstrap / rollback 的历史回溯上限（条目数；越界视为无树提交——
/// 分支链被非树提交淹没的场景属配置错误，宁可空树 + 上层诊断）。
pub const WALK_LIMIT: usize = 64;
/// 路径总长上限（字节）。
pub const PATH_MAX: usize = 128;
/// 树条目 reserved=0：CLOCK-1 及更早（无 mtime 字段）。
const TREE_RESERVED_V0: u8 = 0;
/// 树条目 reserved=1：CLOCK-2（size 后跟 mtime u64 LE）。
const TREE_RESERVED_V1: u8 = 1;
/// v0 固定头（path_len + kind + reserved + object + size）。
const ENTRY_FIXED_V0: usize = 44;
/// v1 固定头（v0 + mtime）。
const ENTRY_FIXED_V1: usize = 52;

/// 树条目类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EntryKind {
    File = 1,
    Dir = 2,
}

impl EntryKind {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(EntryKind::File),
            2 => Some(EntryKind::Dir),
            _ => None,
        }
    }
}

/// POSIX 门面虚拟 inode 号（不落树、不 checkout）。
///
/// - `"/"` → `1`
/// - 目录：`blake3(b"LFDI" || path)` 前 8 字节 LE，最高位置 1。
///   `path` 必须是绝对路径、UTF-8、无尾 `/`（根不走此式）。
/// - 文件：内容 commit 地址前 8 字节 LE。覆盖写换对象 → ino 变
///   （刻意 POSIX 偏差；硬链后路按对象身份才稳）。
pub fn virtual_ino(path: &str, kind: EntryKind, object: &Hash) -> u64 {
    if path == "/" {
        return 1;
    }
    match kind {
        EntryKind::Dir => {
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"LFDI");
            hasher.update(path.as_bytes());
            let d = *hasher.finalize().as_bytes();
            let mut ino = u64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]);
            ino |= 1u64 << 63;
            if ino == 1 {
                ino = 1u64 << 63;
            }
            ino
        }
        EntryKind::File => u64::from_le_bytes([
            object.as_bytes()[0],
            object.as_bytes()[1],
            object.as_bytes()[2],
            object.as_bytes()[3],
            object.as_bytes()[4],
            object.as_bytes()[5],
            object.as_bytes()[6],
            object.as_bytes()[7],
        ]),
    }
}

/// 一条树条目：路径 + 类型 + 对象地址（File = 内容提交地址；Dir = ZERO）
/// + 文件字节数（Dir = 0）+ mtime（rdtime ticks；0 = 未知）。
/// size/mtime 随写落入树，STAT 不得再 checkout
/// （AD-3 客户端块 offset 0 = `/bin/shell` .text）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsEntry {
    pub path: String,
    pub kind: EntryKind,
    pub object: Hash,
    pub size: u64,
    pub mtime: u64,
}

/// FsBackend 结构化错误（无 panic、无静默）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsError {
    /// 下层存储错误（提交/检出/分支操作失败）。
    Store(Error),
    /// 路径不存在。
    NotFound { path: String },
    /// 路径存在但不是目录（ls 非目录、写经文件中转等）。
    NotADirectory { path: String },
    /// 路径存在但是目录（read / rm 目录等）。
    IsADirectory { path: String },
    /// mkdir 目标已存在（文件或目录均拒绝——不静默覆盖）。
    AlreadyExists { path: String },
    /// 容量边界（树序列化超上限）。
    NoSpace,
    /// 路径非法（非绝对 / 空分量 / `.`/`..` / 尾斜杠 / 超长）。
    BadPath { path: String },
}

impl core::fmt::Display for FsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            FsError::Store(e) => write!(f, "store error: {e}"),
            FsError::NotFound { path } => write!(f, "ENOENT: {path}"),
            FsError::NotADirectory { path } => write!(f, "ENOTDIR: {path}"),
            FsError::IsADirectory { path } => write!(f, "EISDIR: {path}"),
            FsError::AlreadyExists { path } => write!(f, "EEXIST: {path}"),
            FsError::NoSpace => write!(f, "ENOSPC: tree serialization over cap"),
            FsError::BadPath { path } => write!(f, "EINVAL path: {path}"),
        }
    }
}

impl core::error::Error for FsError {}

impl From<Error> for FsError {
    fn from(e: Error) -> Self {
        FsError::Store(e)
    }
}

/// lorefs 的存储接入面（最小语义集）：内容提交 / 内容检出 / 分支操作。
///
/// - host：`FsStore for Repo<B>`（真实 E2a 语义 + 去重统计证据）；
/// - 系统：service-vfs 的 IPC 实现（store 既有命令 + 共享块数据面）。
pub trait FsStore {
    /// 提交 `content` 到**当前分支**，返回新修订地址（父链由实现方维护）。
    fn commit_content(&mut self, content: &[u8]) -> Result<Hash, Error>;
    /// 检出修订地址的内容（逐对象哈希校验由实现方保证——E2a 语义）。
    fn checkout_content(&self, revision: &Hash) -> Result<Vec<u8>, Error>;
    /// 在当前 tip 创建分支（已存在 → Err）。
    fn branch_create(&mut self, name: &str) -> Result<(), Error>;
    /// 切换分支（不存在 → Err）。
    fn branch_switch(&mut self, name: &str) -> Result<(), Error>;
    /// 分支修订地址链（最新在前；空分支 = 空）。
    fn branch_revisions(&self, name: &str) -> Result<Vec<Hash>, Error>;
}

impl<B: StoreBackend> FsStore for Repo<B> {
    fn commit_content(&mut self, content: &[u8]) -> Result<Hash, Error> {
        Ok(self.commit(content)?.commit.address())
    }

    fn checkout_content(&self, revision: &Hash) -> Result<Vec<u8>, Error> {
        self.checkout(revision)
    }

    fn branch_create(&mut self, name: &str) -> Result<(), Error> {
        self.create_branch(name)
    }

    fn branch_switch(&mut self, name: &str) -> Result<(), Error> {
        self.switch_branch(name)
    }

    fn branch_revisions(&self, name: &str) -> Result<Vec<Hash>, Error> {
        Ok(self
            .history(name)?
            .into_iter()
            .map(|c| c.address())
            .collect())
    }
}

/// 规范化绝对路径校验：以 `/` 起、无空分量、无 `.`/`..`、无尾 `/`
/// （根 `/` 单独放行——仅 ls/stat 接受）、总长 ≤ PATH_MAX。
fn check_path(path: &str, allow_root: bool) -> Result<(), FsError> {
    let bad = || FsError::BadPath {
        path: path.to_string(),
    };
    if path.len() > PATH_MAX {
        return Err(bad());
    }
    if path == "/" {
        if allow_root {
            return Ok(());
        }
        return Err(bad());
    }
    if !path.starts_with('/') || path.ends_with('/') {
        return Err(bad());
    }
    for comp in path[1..].split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return Err(bad());
        }
    }
    Ok(())
}

/// 恢复树使用与编辑面相同的绝对路径规则，并要求每个父条目是目录。
fn validate_tree_namespace(entries: &[FsEntry]) -> Result<(), FsError> {
    for entry in entries {
        check_path(&entry.path, false)?;
        if let Some(i) = entry.path.rfind('/') {
            if i > 0 {
                let parent = &entry.path[..i];
                match entries.binary_search_by(|candidate| candidate.path.as_str().cmp(parent)) {
                    Ok(index) if entries[index].kind == EntryKind::Dir => {}
                    Ok(_) => {
                        return Err(FsError::NotADirectory {
                            path: parent.to_string(),
                        })
                    }
                    Err(_) => {
                        return Err(FsError::NotFound {
                            path: parent.to_string(),
                        })
                    }
                }
            }
        }
    }
    Ok(())
}

/// 序列化树（canonical：条目按 path 排序由调用方保证）。
/// CLOCK-2：reserved=1 + size 后跟 mtime（新树一律 v1）。
fn serialize_tree(entries: &[FsEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + entries.len() * 64);
    out.extend_from_slice(&TREE_MAGIC.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        let path = e.path.as_bytes();
        out.extend_from_slice(&(path.len() as u16).to_le_bytes());
        out.push(e.kind as u8);
        out.push(TREE_RESERVED_V1);
        out.extend_from_slice(e.object.as_bytes());
        out.extend_from_slice(&e.size.to_le_bytes());
        out.extend_from_slice(&e.mtime.to_le_bytes());
        out.extend_from_slice(path);
    }
    out
}

/// 严格解析树序列化（魔数 / 类型合法 / reserved∈{0,1} / 路径严格递增 /
/// 长度逐条自洽且无尾部冗余）。reserved=0 → mtime=0（CLOCK-1 树）。
fn parse_tree(bytes: &[u8]) -> Option<Vec<FsEntry>> {
    if bytes.len() < 8 {
        return None;
    }
    if u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) != TREE_MAGIC {
        return None;
    }
    let count = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    // 容量防御：损坏输入的 count 可达 u32 上限——以实际字节数的下界截断。
    let mut entries = Vec::with_capacity(count.min(bytes.len() / ENTRY_FIXED_V0));
    let mut pos = 8usize;
    let mut prev = String::new();
    for _ in 0..count {
        if pos + 4 > bytes.len() {
            return None;
        }
        let plen = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        let reserved = bytes[pos + 3];
        let fixed = match reserved {
            TREE_RESERVED_V0 => ENTRY_FIXED_V0,
            TREE_RESERVED_V1 => ENTRY_FIXED_V1,
            _ => return None,
        };
        if plen == 0 || pos + fixed + plen > bytes.len() {
            return None;
        }
        let kind = EntryKind::from_u8(bytes[pos + 2])?;
        let mut raw = [0u8; 32];
        raw.copy_from_slice(&bytes[pos + 4..pos + 36]);
        let mut size_raw = [0u8; 8];
        size_raw.copy_from_slice(&bytes[pos + 36..pos + 44]);
        let size = u64::from_le_bytes(size_raw);
        let mtime = if reserved == TREE_RESERVED_V1 {
            let mut t = [0u8; 8];
            t.copy_from_slice(&bytes[pos + 44..pos + 52]);
            u64::from_le_bytes(t)
        } else {
            0
        };
        let path_off = pos + fixed;
        let path = core::str::from_utf8(&bytes[path_off..path_off + plen])
            .ok()?
            .to_string();
        if path <= prev {
            return None; // 严格递增（canonical）
        }
        prev = path.clone();
        entries.push(FsEntry {
            path,
            kind,
            object: Hash::from(raw),
            size,
            mtime,
        });
        pos += fixed + plen;
    }
    if pos != bytes.len() {
        return None; // 尾部冗余 = 非规范编码
    }
    Some(entries)
}

/// lorefs 后端：树状态 + 分支 tip 追踪 + 编辑/遍历/快照/回滚。
pub struct FsBackend<S: FsStore> {
    store: S,
    /// 当前分支名（= 仓库当前分支；rollback/snapshot 同步维护）。
    current: String,
    /// 各分支的 FS 树 tip（ZERO = 该分支尚无树提交 = 空树）。
    tips: Vec<(String, Hash)>,
    /// 当前根树（按 path 严格递增）。
    tree: Vec<FsEntry>,
    /// 树序列化上限（默认 [`MAX_TREE_BYTES`]；测试可调小验证 NoSpace）。
    tree_cap: usize,
    /// 历史（bootstrap/rollback）回溯上限。
    walk_limit: usize,
}

impl<S: FsStore> FsBackend<S> {
    /// 空树起始（当前分支 = main）；lorefs 首个操作前调用 [`Self::bootstrap`]。
    pub fn new(store: S) -> Self {
        FsBackend {
            store,
            current: String::from(crate::store::DEFAULT_BRANCH),
            tips: Vec::new(),
            tree: Vec::new(),
            tree_cap: MAX_TREE_BYTES,
            walk_limit: WALK_LIMIT,
        }
    }

    /// 测试入口：收紧树上限（NoSpace 负向验证）。
    pub fn with_tree_cap(mut self, cap: usize) -> Self {
        self.tree_cap = cap;
        self
    }

    /// bootstrap：在当前分支历史上定位最新树提交（跳过非树提交），
    /// 恢复 FS 根。无树提交（空仓 / 仅 blob 提交）= 空树。
    pub fn bootstrap(&mut self) -> Result<(), FsError> {
        let revisions = self.store.branch_revisions(&self.current)?;
        if let Some((tip, tree)) = self.find_newest_tree(&revisions)? {
            self.tree = tree;
            self.set_tip(tip);
        }
        Ok(())
    }

    /// 分支名。
    pub fn current_branch(&self) -> &str {
        &self.current
    }

    /// 当前 FS 树 tip（ZERO = 空树；诊断/测试）。
    pub fn tip(&self) -> Hash {
        self.tips
            .iter()
            .find(|(n, _)| n == &self.current)
            .map(|(_, h)| *h)
            .unwrap_or(Hash::ZERO)
    }

    /// 树条目快照（诊断/测试）。
    pub fn entries(&self) -> &[FsEntry] {
        &self.tree
    }

    /// 只读访问存储接入面（诊断/测试；写路径只能经本库语义方法）。
    pub fn store(&self) -> &S {
        &self.store
    }

    /// 可变访问存储接入面（host 测试的 blob 交错注入；系统侧不经此路径）。
    pub fn store_mut(&mut self) -> &mut S {
        &mut self.store
    }

    /// 取回存储接入面（host 测试的同后端重建 / into_store 交接）。
    pub fn into_store(self) -> S {
        self.store
    }

    /// stat：根或任意条目 → (类型, 对象地址；Dir = ZERO)。
    pub fn stat(&self, path: &str) -> Result<(EntryKind, Hash), FsError> {
        check_path(path, true)?;
        if path == "/" {
            return Ok((EntryKind::Dir, Hash::ZERO));
        }
        match self.find(path) {
            Some(e) => Ok((e.kind, e.object)),
            None => Err(FsError::NotFound {
                path: path.to_string(),
            }),
        }
    }

    /// STAT 元数据（FS-4 + CLOCK-2）：(kind, size, mtime)。目录 size=0；
    /// 文件 = 写入时记下的字节数。mtime = 树上 ticks（v0 树 = 0）。
    /// 不得 checkout（store I/O 打客户端块 offset 0）。根 `/` mtime=0。
    pub fn stat_meta(&self, path: &str) -> Result<(EntryKind, u64, u64), FsError> {
        let (kind, _) = self.stat(path)?;
        if path == "/" {
            return Ok((kind, 0, 0));
        }
        match self.find(path) {
            Some(e) => {
                let size = if e.kind == EntryKind::File { e.size } else { 0 };
                Ok((e.kind, size, e.mtime))
            }
            None => Err(FsError::NotFound {
                path: path.to_string(),
            }),
        }
    }

    /// ls：目录的直接子条目（名字 + 类型；按 path 序）。
    pub fn ls(&self, path: &str) -> Result<Vec<(String, EntryKind)>, FsError> {
        check_path(path, true)?;
        if path != "/" {
            match self.find(path) {
                Some(e) if e.kind == EntryKind::Dir => {}
                Some(_) => {
                    return Err(FsError::NotADirectory {
                        path: path.to_string(),
                    })
                }
                None => {
                    return Err(FsError::NotFound {
                        path: path.to_string(),
                    })
                }
            }
        }
        // 直接子条目 = path 前缀 + 恰一级更深（根的条目本身即一级）。
        Ok(self
            .tree
            .iter()
            .filter(|e| {
                let rest = match e.path.strip_prefix(path) {
                    Some(r) if path == "/" => r,
                    Some(r) if r.starts_with('/') => &r[1..],
                    _ => return false,
                };
                !rest.is_empty() && !rest.contains('/')
            })
            .map(|e| {
                let name = e.path.rsplit('/').next().unwrap_or("").to_string();
                (name, e.kind)
            })
            .collect())
    }

    /// read：文件内容检出（条目对象 → 逐对象哈希校验的字节）。
    pub fn read(&mut self, path: &str) -> Result<Vec<u8>, FsError> {
        check_path(path, false)?;
        let object = match self.find(path) {
            Some(e) if e.kind == EntryKind::File => e.object,
            Some(_) => {
                return Err(FsError::IsADirectory {
                    path: path.to_string(),
                })
            }
            None => {
                return Err(FsError::NotFound {
                    path: path.to_string(),
                })
            }
        };
        Ok(self.store.checkout_content(&object)?)
    }

    /// write：内容提交 → 树编辑 → 新树提交 → tip 推进（CoW，父链保留）。
    /// `mtime` 由调用方注入（vfs = `syscall::time()`；host 测试可写 0）。
    pub fn write(&mut self, path: &str, content: &[u8], mtime: u64) -> Result<(), FsError> {
        check_path(path, false)?;
        self.require_parent_dir(path)?;
        if let Some(e) = self.find(path) {
            if e.kind != EntryKind::File {
                return Err(FsError::IsADirectory {
                    path: path.to_string(),
                });
            }
        }
        let object = self.store.commit_content(content)?;
        let entry = FsEntry {
            path: path.to_string(),
            kind: EntryKind::File,
            object,
            size: content.len() as u64,
            mtime,
        };
        self.commit_edited(|tree| {
            match tree.iter().position(|e| e.path == path) {
                Some(i) => tree[i] = entry, // 覆盖写（同路径新版本）
                None => tree.push(entry),
            }
            tree.sort_by(|a, b| a.path.cmp(&b.path));
        })
    }

    /// mkdir：空目录条目（object = ZERO）。父目录必须存在且为目录。
    /// `mtime` 由调用方注入（同 [`Self::write`]）。
    pub fn mkdir(&mut self, path: &str, mtime: u64) -> Result<(), FsError> {
        check_path(path, false)?;
        self.require_parent_dir(path)?;
        if self.find(path).is_some() {
            return Err(FsError::AlreadyExists {
                path: path.to_string(),
            });
        }
        let entry = FsEntry {
            path: path.to_string(),
            kind: EntryKind::Dir,
            object: Hash::ZERO,
            size: 0,
            mtime,
        };
        self.commit_edited(|tree| {
            tree.push(entry);
            tree.sort_by(|a, b| a.path.cmp(&b.path));
        })
    }

    /// rm：删除文件条目（目录 → EISDIR；目录删除非 POC 语义）。
    pub fn rm(&mut self, path: &str) -> Result<(), FsError> {
        check_path(path, false)?;
        match self.find(path) {
            Some(e) if e.kind == EntryKind::File => {}
            Some(_) => {
                return Err(FsError::IsADirectory {
                    path: path.to_string(),
                })
            }
            None => {
                return Err(FsError::NotFound {
                    path: path.to_string(),
                })
            }
        }
        self.commit_edited(|tree| {
            tree.retain(|e| e.path != path);
            // 孤儿清理：被删文件的子条目不存在（rm 仅文件），无需级联。
        })
    }

    /// snapshot：分支 create + switch（与既有 snapshot 同源）；FS tip 记忆
    /// 到新分支（后续写落在新分支 = 快照语义）。
    pub fn snapshot(&mut self, name: &str) -> Result<(), FsError> {
        let tip = self.tip();
        self.store.branch_create(name)?;
        self.store.branch_switch(name)?;
        self.current = name.to_string();
        self.set_tip(tip);
        Ok(())
    }

    /// rollback：分支 switch + FS 根恢复（tip 已知 → 直接恢复；未知分支 →
    /// 沿其历史定位最新树提交）。根挂载整树回滚（内容随 tip 恢复）。
    pub fn rollback(&mut self, name: &str) -> Result<(), FsError> {
        // 先完整读取并验证候选根；任何检出、解析或 namespace 错误都保持
        // store 分支与当前 FS 状态不变。
        let (tip, tree) = if let Some((_, tip)) = self.tips.iter().find(|(n, _)| n == name) {
            let tip = *tip;
            let tree = if tip.is_zero() {
                Vec::new()
            } else {
                let tree = parse_tree(&self.store.checkout_content(&tip)?)
                    .ok_or(Error::MalformedObject { address: tip })?;
                validate_tree_namespace(&tree)?;
                tree
            };
            (tip, tree)
        } else {
            // 未知分支（外部创建）：历史定位最新树提交。
            let revisions = self.store.branch_revisions(name)?;
            match self.find_newest_tree(&revisions)? {
                Some((tip, tree)) => (tip, tree),
                None => (Hash::ZERO, Vec::new()),
            }
        };

        self.store.branch_switch(name)?;
        self.current = name.to_string();
        self.tree = tree;
        self.set_tip(tip);
        Ok(())
    }

    // ---- 内部 ----

    fn find(&self, path: &str) -> Option<&FsEntry> {
        self.tree.iter().find(|e| e.path == path)
    }

    /// 父目录必须存在且为目录（写 /a/b 时 /a 必须是目录条目或根）。
    fn require_parent_dir(&self, path: &str) -> Result<(), FsError> {
        match path.rfind('/') {
            Some(0) => Ok(()), // 父 = 根
            Some(i) => {
                let parent = &path[..i];
                match self.find(parent) {
                    Some(e) if e.kind == EntryKind::Dir => Ok(()),
                    Some(_) => Err(FsError::NotADirectory {
                        path: parent.to_string(),
                    }),
                    None => Err(FsError::NotFound {
                        path: parent.to_string(),
                    }),
                }
            }
            None => Err(FsError::BadPath {
                path: path.to_string(),
            }),
        }
    }

    /// 应用编辑 → 序列化（超上限 → NoSpace，树不推进）→ 提交 → tip 推进。
    fn commit_edited<F: FnOnce(&mut Vec<FsEntry>)>(&mut self, edit: F) -> Result<(), FsError> {
        let mut next = self.tree.clone();
        edit(&mut next);
        let bytes = serialize_tree(&next);
        if bytes.len() > self.tree_cap {
            return Err(FsError::NoSpace);
        }
        let tip = self.store.commit_content(&bytes)?;
        self.tree = next;
        self.set_tip(tip);
        Ok(())
    }

    fn set_tip(&mut self, tip: Hash) {
        let current = self.current.clone();
        for (name, t) in &mut self.tips {
            if *name == current {
                *t = tip;
                return;
            }
        }
        self.tips.push((current, tip));
    }

    /// 沿修订链（最新在前）找首个树提交；越界（walk_limit 内无树）= 无。
    fn find_newest_tree(
        &self,
        revisions: &[Hash],
    ) -> Result<Option<(Hash, Vec<FsEntry>)>, FsError> {
        for rev in revisions.iter().take(self.walk_limit) {
            let bytes = self.store.checkout_content(rev)?;
            if let Some(tree) = parse_tree(&bytes) {
                validate_tree_namespace(&tree)?;
                return Ok(Some((*rev, tree)));
            }
        }
        Ok(None)
    }
}
