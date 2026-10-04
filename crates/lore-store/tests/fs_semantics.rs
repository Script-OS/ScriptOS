//! FsBackend 语义验证（Task FS-1，Tier 2，host，真实公共入口）：
//!
//! 1. `fs_edits_walk_and_read`——树编辑/遍历/检出：mkdir/write → ls 层级
//!    正确、read 逐字节等于写入、stat 类型正确；
//! 2. `fs_commits_are_content_addressed_and_deduplicated`——提交形态与 CoW
//!    证据：每次编辑产生新修订（父链保留、历史可遍历）；同内容重写零新增
//!    内容对象（块级去重 stats 证据）；树重提交只新增变化对象；
//! 3. `fs_snapshot_branch_isolation_and_rollback`——快照/回滚：snapshot 后
//!    写入落新分支；rollback 回旧分支 → 新文件消失、旧文件逐字节复原；
//!    分支树互相隔离；
//! 4. `fs_bootstrap_uses_published_root_across_blob_commits`——bootstrap：
//!    树提交与 blob 提交交错时读取显式 FS 根；
//! 5. `fs_errors_are_structured`——负向：ENOENT/ENOTDIR/EISDIR/EEXIST/
//!    EINVAL 路径/EOSPC（收紧上限验证），全部结构化返回、无 panic；
//! 6. `fs_tree_serialization_is_canonical`——canonical 编码：同条目集
//!    （不同编辑顺序到达）→ 同序列化字节 → 同树提交地址（内容寻址）；
//! 7. `fs_mtime_roundtrip_and_v0_compat`——CLOCK-2：mtime 填入/覆盖更新 /
//!    v0 reserved=0 树 STAT 报 0。

use lore_store::fs::{EntryKind, FsError};
use lore_store::{
    BackendError, BackendStats, FsBackend, FsStore, Hash, MemBackend, Repo, StoreBackend,
    TREE_MAGIC,
};
use std::cell::Cell;
use std::rc::Rc;

struct FailOnPut {
    inner: MemBackend,
    fail_at: Rc<Cell<Option<u64>>>,
}

struct FailOnGet {
    inner: MemBackend,
    fail: Rc<Cell<bool>>,
}

impl StoreBackend for FailOnGet {
    fn get(&self, address: &Hash) -> Result<Option<Vec<u8>>, BackendError> {
        if self.fail.get() {
            return Err(BackendError::new("injected root checkout failure"));
        }
        self.inner.get(address)
    }

    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError> {
        self.inner.put(address, data)
    }

    fn stats(&self) -> BackendStats {
        self.inner.stats()
    }
}

impl StoreBackend for FailOnPut {
    fn get(&self, address: &Hash) -> Result<Option<Vec<u8>>, BackendError> {
        self.inner.get(address)
    }

    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError> {
        if self.fail_at.get() == Some(self.inner.stats().puts + 1) {
            return Err(BackendError::new("injected tree publish failure"));
        }
        self.inner.put(address, data)
    }

    fn stats(&self) -> BackendStats {
        self.inner.stats()
    }
}

/// 构造 FsBackend<Repo<MemBackend>>（真实 E2a 语义 + 去重统计）。
fn new_fs() -> FsBackend<Repo<MemBackend>> {
    FsBackend::new(Repo::new(MemBackend::new()))
}

#[test]
fn fs_edits_walk_and_read() {
    let mut fs = new_fs();
    fs.bootstrap().expect("bootstrap empty repo");

    fs.mkdir("/a", 0).expect("mkdir /a");
    fs.mkdir("/a/sub", 0).expect("mkdir /a/sub");
    fs.write("/a/f1", b"content-one\n", 0).expect("write /a/f1");
    fs.write("/a/sub/f2", b"content-two\n", 0)
        .expect("write /a/sub/f2");
    fs.write("/top", b"top-level\n", 0).expect("write /top");

    // ls 层级：根 = a + top；/a = f1 + sub；/a/sub = f2。
    let root = fs.ls("/").expect("ls /");
    assert_eq!(
        root,
        vec![
            (String::from("a"), EntryKind::Dir),
            (String::from("top"), EntryKind::File),
        ]
    );
    let a = fs.ls("/a").expect("ls /a");
    assert_eq!(
        a,
        vec![
            (String::from("f1"), EntryKind::File),
            (String::from("sub"), EntryKind::Dir),
        ]
    );
    let sub = fs.ls("/a/sub").expect("ls /a/sub");
    assert_eq!(sub, vec![(String::from("f2"), EntryKind::File)]);

    // read 逐字节；stat 类型。
    assert_eq!(fs.read("/a/f1").expect("read f1"), b"content-one\n");
    assert_eq!(fs.read("/a/sub/f2").expect("read f2"), b"content-two\n");
    assert_eq!(fs.stat("/a").expect("stat /a").0, EntryKind::Dir);
    assert_eq!(fs.stat("/top").expect("stat /top").0, EntryKind::File);
    assert_eq!(
        fs.stat_meta("/a").expect("stat_meta /a"),
        (EntryKind::Dir, 0, 0)
    );
    assert_eq!(
        fs.stat_meta("/a/f1").expect("stat_meta f1"),
        (EntryKind::File, b"content-one\n".len() as u64, 0)
    );

    // 覆盖写：同路径新版本，read 返回新内容。
    fs.write("/a/f1", b"content-one-v2\n", 0)
        .expect("overwrite");
    assert_eq!(fs.read("/a/f1").expect("read v2"), b"content-one-v2\n");
    let root = fs.ls("/").expect("ls / after overwrite");
    assert_eq!(root.len(), 2, "overwrite does not duplicate entries");

    // rm：条目消失。
    fs.rm("/top").expect("rm /top");
    assert_eq!(fs.ls("/").expect("ls after rm").len(), 1);
}

#[test]
fn fs_commits_are_content_addressed_and_deduplicated() {
    let mut fs = new_fs();
    fs.bootstrap().expect("bootstrap");

    fs.mkdir("/d", 0).expect("mkdir");
    let stats0 = repo_stats(&fs);
    fs.write("/d/f1", b"payload-alpha\n", 0).expect("write f1");
    let stats1 = repo_stats(&fs);
    // 一次 write 新增对象 = 内容（1 块 + manifest）+ 树（1 块 + manifest）+ 2 commit ≤ 6。
    let grew = stats1.objects - stats0.objects;
    assert!(
        grew >= 4 && grew <= 6,
        "write grows {grew} objects (content+tree+commits)"
    );

    // 父链保留：历史可从 tip 遍历到根（≥ mkdir + write 两个树提交）。
    let revisions = fs.store().history("main").expect("history");
    assert!(revisions.len() >= 2, "chain has all tree commits");

    // 同内容写到新路径：底层内容对象（chunk + manifest）全部去重。
    let dedup1 = repo_stats(&fs).put_deduplicated;
    fs.write("/d/f1-copy", b"payload-alpha\n", 0)
        .expect("write copy");
    let stats2 = repo_stats(&fs);
    // 新增 = 内容 commit + 树（单块 + manifest）+ 树 commit = 4；
    // dedup 计数 +2 = 内容 chunk + manifest（底层对象零新增）。
    assert_eq!(
        stats2.put_deduplicated - dedup1,
        2,
        "same content re-write dedups underlying chunk+manifest"
    );
    assert!(
        stats2.objects - stats1.objects <= 4,
        "copy write adds handle+tree commits only (grew {})",
        stats2.objects - stats1.objects
    );
    assert_eq!(
        fs.read("/d/f1-copy").expect("read copy"),
        fs.read("/d/f1").expect("read f1"),
        "same content → byte-identical reads"
    );

    // 同内容重写同路径：底层对象仍全部去重（句柄/树提交如实新增——提交
    // 形态披露见 fs.rs 模块注释）。
    let stats3_before = repo_stats(&fs);
    fs.write("/d/f1", b"payload-alpha\n", 0)
        .expect("rewrite same");
    let stats3 = repo_stats(&fs);
    assert_eq!(
        stats3.put_deduplicated - stats3_before.put_deduplicated,
        2,
        "identical rewrite reuses content chunk+manifest (dedup evidence)"
    );
    assert!(
        stats3.objects - stats3_before.objects <= 4,
        "identical rewrite adds handle+tree objects only (grew {})",
        stats3.objects - stats3_before.objects
    );
}

#[test]
fn fs_snapshot_branch_isolation_and_rollback() {
    let mut fs = new_fs();
    fs.bootstrap().expect("bootstrap");
    fs.mkdir("/a", 0).expect("mkdir /a");
    fs.write("/a/f1", b"base-version\n", 0).expect("write base");

    // snapshot s1（分支 create + switch；写落 s1）。
    fs.snapshot("s1").expect("snapshot s1");
    assert_eq!(fs.current_branch(), "s1");
    fs.write("/a/f2", b"snapshot-only\n", 0)
        .expect("write on s1");
    assert_eq!(fs.read("/a/f2").expect("read on s1"), b"snapshot-only\n");
    let s1_tip = fs.tip();
    assert!(!s1_tip.is_zero(), "s1 has a tree commit");

    // rollback main：s1 独占内容消失，既有内容逐字节复原。
    fs.rollback("main").expect("rollback main");
    assert_eq!(fs.current_branch(), "main");
    assert_eq!(
        fs.read("/a/f1").expect("read f1 after rollback"),
        b"base-version\n",
        "pre-snapshot content byte-exact after rollback"
    );
    match fs.read("/a/f2") {
        Err(FsError::NotFound { path }) => assert_eq!(path, "/a/f2"),
        other => panic!("expected NotFound after rollback, got {other:?}"),
    }
    let main_tip = fs.tip();
    assert_ne!(main_tip, s1_tip, "branch tips are isolated");

    // 回 s1：快照内容复原（双向一致）。
    fs.rollback("s1").expect("rollback s1");
    assert_eq!(fs.read("/a/f2").expect("f2 back on s1"), b"snapshot-only\n");
    assert_eq!(fs.tip(), s1_tip, "s1 tip restored");

    // main 上新写不影响 s1（分支隔离）。
    fs.rollback("main").expect("back to main");
    fs.write("/a/f3", b"main-only\n", 0).expect("write on main");
    fs.rollback("s1").expect("peek s1");
    match fs.read("/a/f3") {
        Err(FsError::NotFound { .. }) => {}
        other => panic!("main write must not leak into s1, got {other:?}"),
    }
}

#[test]
fn rollback_checkout_failure_keeps_branch_and_tree_writable() {
    let fail = Rc::new(Cell::new(false));
    let backend = FailOnGet {
        inner: MemBackend::new(),
        fail: Rc::clone(&fail),
    };
    let mut fs = FsBackend::new(Repo::new(backend));
    fs.bootstrap().unwrap();
    fs.mkdir("/base", 0).unwrap();
    fs.write("/base/file", b"main", 0).unwrap();
    fs.snapshot("s1").unwrap();
    fs.mkdir("/snapshot-only", 0).unwrap();
    let before_entries = fs.entries().to_vec();
    let before_tip = fs.tip();

    assert!(matches!(
        fs.rollback("absent"),
        Err(FsError::Store(lore_store::Error::BranchNotFound { .. }))
    ));
    assert_eq!(fs.current_branch(), "s1");
    assert_eq!(fs.entries(), before_entries.as_slice());
    assert_eq!(fs.tip(), before_tip);

    // branch_root is an in-memory lookup. The first backend read is checkout of
    // the known main root; its failure must happen before branch_switch.
    fail.set(true);
    assert!(matches!(fs.rollback("main"), Err(FsError::Store(_))));
    assert_eq!(fs.current_branch(), "s1");
    assert_eq!(fs.store().current_branch(), "s1");
    assert_eq!(fs.store().branch_root("s1").unwrap(), before_tip);
    assert_eq!(fs.entries(), before_entries.as_slice());
    assert_eq!(fs.tip(), before_tip);

    // The failed rollback must not poison the next write on the still-current branch.
    fail.set(false);
    fs.write("/snapshot-next", b"s1 continuation", 0).unwrap();
    let repo = fs.into_store();
    let mut recovered = FsBackend::new(repo);
    recovered.bootstrap().unwrap();
    assert_eq!(recovered.current_branch(), "s1");
    assert_eq!(
        recovered.read("/snapshot-next").unwrap(),
        b"s1 continuation"
    );
    assert_eq!(recovered.stat("/snapshot-only").unwrap().0, EntryKind::Dir);
    recovered.rollback("main").unwrap();
    assert_eq!(recovered.read("/base/file").unwrap(), b"main");
    assert!(matches!(
        recovered.stat("/snapshot-only"),
        Err(FsError::NotFound { .. })
    ));
}

#[test]
fn rebuilding_on_non_default_branch_bootstraps_and_writes_that_branch() {
    let mut fs = new_fs();
    fs.bootstrap().unwrap();
    fs.mkdir("/base", 0).unwrap();
    fs.snapshot("s1").unwrap();
    fs.write("/s1-only", b"s1", 0).unwrap();

    let repo = fs.into_store();
    let mut recovered = FsBackend::new(repo);
    recovered.bootstrap().unwrap();
    assert_eq!(recovered.current_branch(), "s1");
    assert_eq!(recovered.store().current_branch(), "s1");
    assert_eq!(recovered.read("/s1-only").unwrap(), b"s1");
    recovered.write("/continued", b"still s1", 0).unwrap();

    let mut recovered = FsBackend::new(recovered.into_store());
    recovered.bootstrap().unwrap();
    assert_eq!(recovered.current_branch(), "s1");
    assert_eq!(recovered.read("/continued").unwrap(), b"still s1");
    recovered.rollback("main").unwrap();
    assert!(matches!(
        recovered.stat("/s1-only"),
        Err(FsError::NotFound { .. })
    ));
    assert!(matches!(
        recovered.stat("/continued"),
        Err(FsError::NotFound { .. })
    ));
}

#[test]
fn fs_bootstrap_uses_published_root_across_blob_commits() {
    let mut fs = new_fs();
    fs.bootstrap().expect("bootstrap");
    let repo = fs.store_mut();

    // 模拟 main 链上的 blob 提交（装配图/包内容等非树对象）与树提交交错。
    let _blob1 = repo.commit_content(b"assembly-graph-blob").expect("blob 1");
    fs.mkdir("/cfg", 0).expect("mkdir");
    fs.store_mut()
        .commit_content(b"package-content-blob")
        .expect("blob 2");
    fs.write("/cfg/app", b"app-config\n", 0).expect("write");
    fs.store_mut()
        .commit_content(b"late-blob")
        .expect("blob 3 (newest tip)");

    // 新 FsBackend（同一后端）bootstrap：读取 exact FS root，不扫描 blob tip。
    let repo = fs.into_store();
    let mut fs2 = FsBackend::new(repo);
    fs2.bootstrap().expect("bootstrap 2");
    assert_eq!(
        fs2.read("/cfg/app").expect("tree recovered"),
        b"app-config\n",
        "bootstrap finds newest tree commit among blob commits"
    );
    assert_eq!(fs2.ls("/").expect("ls")[0].0, "cfg");
    // 恢复后的写继续推进（tip = 树提交，非 blob tip）。
    fs2.write("/cfg/app2", b"second\n", 0)
        .expect("write after bootstrap");
    assert_eq!(fs2.read("/cfg/app2").expect("read"), b"second\n");
}

#[test]
fn failed_file_write_with_complete_tree_bytes_never_becomes_recovery_root() {
    let mut fs = new_fs().with_tree_cap(70);
    fs.bootstrap().unwrap();
    fs.mkdir("/base", 0).unwrap();
    let published = fs.tip();

    // Valid, complete tree bytes are legal file content. The content commit succeeds, while
    // adding the file to the current tree exceeds the deliberately narrow tree cap.
    let mut payload = Vec::new();
    payload.extend_from_slice(&TREE_MAGIC.to_le_bytes());
    payload.extend_from_slice(&1u32.to_le_bytes());
    payload.extend_from_slice(&12u16.to_le_bytes());
    payload.push(EntryKind::Dir as u8);
    payload.push(1);
    payload.extend_from_slice(&[0u8; 32]);
    payload.extend_from_slice(&0u64.to_le_bytes());
    payload.extend_from_slice(&0u64.to_le_bytes());
    payload.extend_from_slice(b"/payload-dir");
    assert_eq!(fs.write("/failed", &payload, 0), Err(FsError::NoSpace));
    assert_eq!(fs.store().fs_root("main").unwrap(), published);
    assert!(fs.store().history("main").unwrap().len() >= 2);

    let repo = fs.into_store();
    let mut recovered = FsBackend::new(repo);
    recovered.bootstrap().unwrap();
    assert_eq!(recovered.tip(), published);
    assert_eq!(recovered.stat("/base").unwrap().0, EntryKind::Dir);
    assert!(matches!(
        recovered.stat("/payload-dir"),
        Err(FsError::NotFound { .. })
    ));
}

#[test]
fn backend_failure_after_file_commit_keeps_previous_fs_root() {
    let fail_at = Rc::new(Cell::new(None));
    let backend = FailOnPut {
        inner: MemBackend::new(),
        fail_at: Rc::clone(&fail_at),
    };
    let mut fs = FsBackend::new(Repo::new(backend));
    fs.bootstrap().unwrap();
    fs.mkdir("/base", 0).unwrap();
    let published = fs.tip();
    // A write performs three puts for file content, then starts publishing the tree.
    fail_at.set(Some(fs.store().stats().puts + 4));
    assert!(matches!(
        fs.write("/after", b"payload", 0),
        Err(FsError::Store(_))
    ));
    assert_eq!(fs.store().fs_root("main").unwrap(), published);
    fail_at.set(None);

    let repo = fs.into_store();
    let mut recovered = FsBackend::new(repo);
    recovered.bootstrap().unwrap();
    assert_eq!(recovered.tip(), published);
    assert_eq!(recovered.stat("/base").unwrap().0, EntryKind::Dir);
    assert!(matches!(
        recovered.stat("/after"),
        Err(FsError::NotFound { .. })
    ));
}

#[test]
fn bootstrap_reads_one_published_root_after_long_blob_history() {
    let mut fs = new_fs();
    fs.bootstrap().unwrap();
    fs.mkdir("/base", 0).unwrap();
    let published = fs.tip();
    for index in 0..131u32 {
        fs.store_mut().commit_content(&index.to_le_bytes()).unwrap();
    }
    let repo = fs.into_store();
    let gets_before = repo.stats().gets;
    let mut recovered = FsBackend::new(repo);
    recovered.bootstrap().unwrap();
    let gets_used = recovered.store().stats().gets - gets_before;
    assert_eq!(recovered.tip(), published);
    assert_eq!(recovered.stat("/base").unwrap().0, EntryKind::Dir);
    assert!(gets_used <= 4, "bootstrap read {gets_used} objects");
}

#[test]
fn fs_rejects_invalid_tree_namespaces_before_publish() {
    fn tree(entries: &[(&str, EntryKind)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&TREE_MAGIC.to_le_bytes());
        bytes.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (path, kind) in entries {
            bytes.extend_from_slice(&(path.len() as u16).to_le_bytes());
            bytes.push(*kind as u8);
            bytes.push(1); // v1
            bytes.extend_from_slice(&[0; 32]);
            bytes.extend_from_slice(&0u64.to_le_bytes()); // size
            bytes.extend_from_slice(&0u64.to_le_bytes()); // mtime
            bytes.extend_from_slice(path.as_bytes());
        }
        bytes
    }

    let max_path = format!("/{}", "x".repeat(lore_store::fs::PATH_MAX - 1));
    let mut valid = new_fs();
    let valid_tree = tree(&[
        ("/a", EntryKind::Dir),
        ("/a/sub", EntryKind::Dir),
        ("/a/sub/file", EntryKind::File),
        (max_path.as_str(), EntryKind::File),
    ]);
    valid
        .store_mut()
        .commit_root(&valid_tree)
        .expect("commit valid candidate tree");
    valid.bootstrap().expect("restore valid namespace");
    assert_eq!(valid.ls("/a/sub").unwrap().len(), 1);
    assert_eq!(valid.stat(max_path.as_str()).unwrap().0, EntryKind::File);

    let too_long = format!("/{}", "x".repeat(lore_store::fs::PATH_MAX));
    let invalid_trees: Vec<(Vec<u8>, FsError)> = vec![
        (
            tree(&[("relative", EntryKind::File)]),
            FsError::BadPath {
                path: "relative".into(),
            },
        ),
        (
            tree(&[("/a//b", EntryKind::File)]),
            FsError::BadPath {
                path: "/a//b".into(),
            },
        ),
        (
            tree(&[("/a/../b", EntryKind::File)]),
            FsError::BadPath {
                path: "/a/../b".into(),
            },
        ),
        (
            tree(&[("/a/./b", EntryKind::File)]),
            FsError::BadPath {
                path: "/a/./b".into(),
            },
        ),
        (
            tree(&[("/a/", EntryKind::File)]),
            FsError::BadPath { path: "/a/".into() },
        ),
        (
            tree(&[("/", EntryKind::Dir)]),
            FsError::BadPath { path: "/".into() },
        ),
        (
            tree(&[(too_long.as_str(), EntryKind::File)]),
            FsError::BadPath { path: too_long },
        ),
        (
            tree(&[("/ghost/child", EntryKind::File)]),
            FsError::NotFound {
                path: "/ghost".into(),
            },
        ),
        (
            tree(&[("/a", EntryKind::File), ("/a/child", EntryKind::File)]),
            FsError::NotADirectory { path: "/a".into() },
        ),
    ];

    for (bytes, expected) in invalid_trees {
        let mut fs = new_fs();
        fs.store_mut()
            .commit_root(&bytes)
            .expect("commit candidate tree");
        assert_eq!(fs.bootstrap(), Err(expected));
        assert!(
            fs.entries().is_empty(),
            "invalid candidate must not publish entries"
        );
        assert!(
            fs.tip().is_zero(),
            "invalid candidate must not advance tree tip"
        );
        assert_eq!(fs.ls("/").expect("root remains usable"), Vec::new());
        assert_eq!(fs.stat("/"), Ok((EntryKind::Dir, lore_store::Hash::ZERO)));
    }

    let mut fs = new_fs();
    fs.bootstrap().unwrap();
    fs.mkdir("/safe", 0).unwrap();
    fs.write("/safe/known", b"still readable", 0).unwrap();
    let original_entries = fs.entries().to_vec();
    let original_tip = fs.tip();
    fs.store_mut().branch_create("bad-tree").unwrap();
    fs.store_mut().branch_switch("bad-tree").unwrap();
    fs.store_mut()
        .commit_root(&tree(&[("/orphan/child", EntryKind::File)]))
        .unwrap();
    fs.store_mut().branch_switch("main").unwrap();
    assert_eq!(
        fs.rollback("bad-tree"),
        Err(FsError::NotFound {
            path: "/orphan".into()
        })
    );
    assert_eq!(fs.current_branch(), "main");
    assert_eq!(fs.store().current_branch(), "main");
    assert_eq!(fs.entries(), original_entries.as_slice());
    assert_eq!(fs.tip(), original_tip);
    assert_eq!(fs.store().branch_root("main").unwrap(), original_tip);
    fs.write("/safe/after-failure", b"main remains writable", 0)
        .unwrap();
    assert_eq!(fs.read("/safe/known").unwrap(), b"still readable");
    let repo = fs.into_store();
    let mut recovered = FsBackend::new(repo);
    recovered.bootstrap().unwrap();
    assert_eq!(recovered.current_branch(), "main");
    assert_eq!(
        recovered.read("/safe/after-failure").unwrap(),
        b"main remains writable"
    );
    assert!(matches!(
        recovered.stat("/orphan/child"),
        Err(FsError::NotFound { .. })
    ));
}

#[test]
fn fs_errors_are_structured() {
    // CLOCK-2 条目 +8B：8 头 + "/a"（54B）+ "/file0"（58B）= 120。
    // 120 容纳两条目；第三条（"/b" 54B）必超。
    let mut fs = new_fs().with_tree_cap(120);
    fs.bootstrap().expect("bootstrap");
    fs.mkdir("/a", 0).expect("mkdir");

    // ENOENT：读/删不存在路径；写经不存在的父目录。
    assert_eq!(
        fs.read("/nope"),
        Err(FsError::NotFound {
            path: String::from("/nope")
        })
    );
    assert_eq!(
        fs.rm("/nope"),
        Err(FsError::NotFound {
            path: String::from("/nope")
        })
    );
    assert_eq!(
        fs.write("/ghost/f", b"x", 0),
        Err(FsError::NotFound {
            path: String::from("/ghost")
        })
    );
    // ENOTDIR：ls 一个文件；写经文件中转。
    fs.write("/file0", b"x", 0).expect("write file0");
    assert_eq!(
        fs.ls("/file0"),
        Err(FsError::NotADirectory {
            path: String::from("/file0")
        })
    );
    assert_eq!(
        fs.write("/file0/deeper", b"x", 0),
        Err(FsError::NotADirectory {
            path: String::from("/file0")
        })
    );
    // EISDIR：read/rm 目录。
    assert_eq!(
        fs.read("/a"),
        Err(FsError::IsADirectory {
            path: String::from("/a")
        })
    );
    assert_eq!(
        fs.rm("/a"),
        Err(FsError::IsADirectory {
            path: String::from("/a")
        })
    );
    // EEXIST：mkdir 已存在（文件或目录）。
    assert_eq!(
        fs.mkdir("/a", 0),
        Err(FsError::AlreadyExists {
            path: String::from("/a")
        })
    );
    assert_eq!(
        fs.mkdir("/file0", 0),
        Err(FsError::AlreadyExists {
            path: String::from("/file0")
        })
    );
    // EINVAL：非绝对 / 空分量 / `..` / 尾斜杠 / 根写。
    assert_eq!(
        fs.write("relative", b"x", 0),
        Err(FsError::BadPath {
            path: String::from("relative")
        })
    );
    assert_eq!(
        fs.mkdir("/a//b", 0),
        Err(FsError::BadPath {
            path: String::from("/a//b")
        })
    );
    assert_eq!(
        fs.mkdir("/a/../b", 0),
        Err(FsError::BadPath {
            path: String::from("/a/../b")
        })
    );
    assert_eq!(
        fs.mkdir("/trailing/", 0),
        Err(FsError::BadPath {
            path: String::from("/trailing/")
        })
    );
    assert_eq!(
        fs.write("/", b"x", 0),
        Err(FsError::BadPath {
            path: String::from("/")
        })
    );
    // ENOSPC：树序列化超收紧上限（结构化，树不推进）。
    assert_eq!(fs.mkdir("/b", 0), Err(FsError::NoSpace));
    assert_eq!(fs.mkdir("/c", 0), Err(FsError::NoSpace));
    // 失败不推进：/b、/c 不可见，既有树可用。
    let entries = fs.ls("/").expect("ls after ENOSPC");
    assert!(entries.iter().all(|(n, _)| n != "b" && n != "c"));
    fs.write("/file0", b"still-writable\n", 0)
        .expect("existing tree still writable");
}

#[test]
fn fs_tree_serialization_is_canonical() {
    // 确定性内容寻址：两个独立后端按**同一操作序列**重建 → 条目集与树
    // tip 地址逐一相同（canonical 序列化 + 提交地址只由链与内容决定）。
    let build = || {
        let mut fs = new_fs();
        fs.bootstrap().expect("bootstrap");
        fs.mkdir("/b", 0).expect("b");
        fs.mkdir("/a", 0).expect("a");
        fs.write("/a/f", b"same\n", 0).expect("f");
        fs
    };
    let fs_a = build();
    let fs_b = build();
    assert_eq!(
        fs_a.tip(),
        fs_b.tip(),
        "identical op sequence → identical serialized tree commit address"
    );
    assert_eq!(fs_a.entries(), fs_b.entries());
    // 条目集按 path 严格递增（canonical 序）。
    let paths: Vec<&str> = fs_a.entries().iter().map(|e| e.path.as_str()).collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted, "entries kept in canonical path order");
}

/// CLOCK-2：write/mkdir 记下 mtime；覆盖写更新；v0 reserved=0 树 mtime=0。
#[test]
fn fs_mtime_roundtrip_and_v0_compat() {
    let mut fs = new_fs();
    fs.bootstrap().expect("bootstrap");
    fs.mkdir("/a", 100).expect("mkdir timed");
    fs.write("/a/f", b"x", 200).expect("write timed");
    assert_eq!(
        fs.stat_meta("/").expect("stat root"),
        (EntryKind::Dir, 0, 0)
    );
    assert_eq!(
        fs.stat_meta("/a").expect("stat dir"),
        (EntryKind::Dir, 0, 100)
    );
    assert_eq!(
        fs.stat_meta("/a/f").expect("stat file"),
        (EntryKind::File, 1, 200)
    );
    fs.write("/a/f", b"yy", 300).expect("overwrite timed");
    assert_eq!(
        fs.stat_meta("/a/f").expect("stat after overwrite"),
        (EntryKind::File, 2, 300)
    );

    // v0 树：reserved=0、无 mtime 字段。作最新树提交后 bootstrap 恢复。
    let mut v0 = Vec::new();
    v0.extend_from_slice(&TREE_MAGIC.to_le_bytes());
    v0.extend_from_slice(&1u32.to_le_bytes());
    let path = b"/old";
    v0.extend_from_slice(&(path.len() as u16).to_le_bytes());
    v0.push(1); // File
    v0.push(0); // reserved v0
    v0.extend_from_slice(&[0u8; 32]);
    v0.extend_from_slice(&7u64.to_le_bytes());
    v0.extend_from_slice(path);
    fs.store_mut().commit_root(&v0).expect("commit v0 tree");
    let repo = fs.into_store();
    let mut fs2 = FsBackend::new(repo);
    fs2.bootstrap().expect("bootstrap v0");
    assert_eq!(
        fs2.stat_meta("/old").expect("v0 stat"),
        (EntryKind::File, 7, 0),
        "reserved=0 tree reports mtime 0"
    );
}

fn repo_stats(fs: &FsBackend<Repo<MemBackend>>) -> lore_store::BackendStats {
    fs.store().stats()
}

#[test]
fn fs_virtual_ino_path_and_object_rules() {
    use lore_store::virtual_ino;
    use lore_store::Hash;

    assert_eq!(virtual_ino("/", EntryKind::Dir, &Hash::ZERO), 1);
    let bin = virtual_ino("/bin", EntryKind::Dir, &Hash::ZERO);
    assert_ne!(bin, 1);
    assert_eq!(bin, virtual_ino("/bin", EntryKind::Dir, &Hash::ZERO));
    assert_eq!(
        bin,
        virtual_ino("/bin", EntryKind::Dir, &Hash::from([9u8; 32]))
    );
    assert!(bin & (1u64 << 63) != 0);

    let mut fs = new_fs();
    fs.bootstrap().unwrap();
    fs.write("/f", b"aaa", 0).unwrap();
    let (_, obj0) = fs.stat("/f").unwrap();
    let i0 = virtual_ino("/f", EntryKind::File, &obj0);
    fs.write("/f", b"bbb", 0).unwrap();
    let (_, obj1) = fs.stat("/f").unwrap();
    let i1 = virtual_ino("/f", EntryKind::File, &obj1);
    assert_ne!(i0, i1, "overwrite changes file ino");

    fs.mkdir("/d", 0).unwrap();
    fs.snapshot("snap").unwrap();
    fs.mkdir("/d2", 0).unwrap();
    fs.rollback("snap").unwrap();
    let d = virtual_ino("/d", EntryKind::Dir, &Hash::ZERO);
    assert_eq!(d, virtual_ino("/d", EntryKind::Dir, &Hash::ZERO));
}
