use lore_store::segment::{SectorIo, SegmentBackend};
use lore_store::{BackendError, Hash, Repo};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
struct Disk(Rc<Medium>);

struct Medium {
    sectors: RefCell<Vec<[u8; 512]>>,
    writes: Cell<usize>,
    // (write number, number of bytes actually written before the failure)
    cut: Cell<Option<(usize, usize)>>,
}

impl Disk {
    fn blank(n: usize) -> Self {
        Self::from_image(vec![[0; 512]; n])
    }

    fn from_image(sectors: Vec<[u8; 512]>) -> Self {
        Self(Rc::new(Medium {
            sectors: RefCell::new(sectors),
            writes: Cell::new(0),
            cut: Cell::new(None),
        }))
    }

    fn open(&self) -> Repo<SegmentBackend<Self>> {
        Repo::open(self.clone()).unwrap()
    }
}

impl SectorIo for Disk {
    fn read(&self, lba: u64, dst: &mut [u8; 512]) -> Result<(), BackendError> {
        *dst = self.0.sectors.borrow()[lba as usize];
        Ok(())
    }

    fn write(&self, lba: u64, src: &[u8; 512]) -> Result<(), BackendError> {
        let n = self.0.writes.get() + 1;
        self.0.writes.set(n);
        let mut sectors = self.0.sectors.borrow_mut();
        if let Some((_, bytes)) = self.0.cut.get().filter(|(at, _)| *at == n) {
            sectors[lba as usize][..bytes].copy_from_slice(&src[..bytes]);
            return Err(BackendError::new("interrupted sector"));
        }
        sectors[lba as usize] = *src;
        Ok(())
    }

    fn sectors(&self) -> u64 {
        self.0.sectors.borrow().len() as u64
    }
}

#[test]
fn branch_history_current_and_exact_fs_root_survive_cold_open() {
    let disk = Disk::blank(100);
    let mut repo = disk.open();
    let base = repo.commit_fs_root(b"main tree").unwrap().commit.address();
    repo.create_branch("snap").unwrap();
    repo.switch_branch("snap").unwrap();
    let changed = repo.commit_fs_root(b"new tree").unwrap().commit.address();
    let latest = repo.commit(b"plain content").unwrap().commit.address();
    let before = repo.stats().objects;
    let hello = repo.put_detached(b"boot app").unwrap();
    drop(repo);
    let mut reopened = disk.open();
    assert_eq!(reopened.current_branch(), "snap");
    assert_eq!(reopened.fs_root("snap").unwrap(), changed);
    assert_eq!(reopened.fs_root("main").unwrap(), base);
    let chain = reopened.history("snap").unwrap();
    assert_eq!(
        chain.iter().map(|c| c.address()).collect::<Vec<_>>(),
        [latest, changed, base]
    );
    assert_eq!(reopened.history("main").unwrap().len(), 1);
    assert_eq!(reopened.checkout(&latest).unwrap(), b"plain content");
    assert_eq!(reopened.checkout(&base).unwrap(), b"main tree");
    assert_eq!(reopened.checkout(&hello).unwrap(), b"boot app");
    let writes = disk.0.writes.get();
    assert_eq!(reopened.put_detached(b"boot app").unwrap(), hello);
    assert_eq!(reopened.stats().objects, before + 3);
    assert_eq!(reopened.stats().put_deduplicated, 3);
    assert_eq!(
        disk.0.writes.get(),
        writes,
        "dedup must not write even an index sector"
    );
}

#[test]
fn graph_is_branch_independent_and_distinguishes_initial_and_explicit_empty() {
    let disk = Disk::blank(32);
    let mut repo = disk.open();
    assert_eq!(repo.backend().package_revisions(), None);
    let a = Hash::from([1; 32]);
    let b = Hash::from([2; 32]);
    repo.save_package_revisions(&[b, a]).unwrap();
    let writes = disk.0.writes.get();
    repo.save_package_revisions(&[a, b]).unwrap();
    assert_eq!(disk.0.writes.get(), writes);
    repo.commit_fs_root(b"branch root").unwrap();
    repo.create_branch("side").unwrap();
    repo.switch_branch("side").unwrap();
    let mut repo = disk.open();
    assert_eq!(repo.backend().package_revisions(), Some(&[a, b][..]));
    repo.save_package_revisions(&[]).unwrap();
    repo.switch_branch("main").unwrap();
    assert_eq!(disk.open().backend().package_revisions(), Some(&[][..]));
}

#[test]
fn interruptions_at_each_sector_leave_the_old_root_and_allow_retry() {
    let disk = Disk::blank(48);
    let initial = disk
        .open()
        .commit_fs_root(b"published")
        .unwrap()
        .commit
        .address();
    let baseline = disk.0.sectors.borrow().clone();
    let payload = vec![0x93; 1800];
    let probe = Disk::from_image(baseline.clone());
    let updated = probe
        .open()
        .commit_fs_root(&payload)
        .unwrap()
        .commit
        .address();
    for write in 1..=probe.0.writes.get() {
        let cut = Disk::from_image(baseline.clone());
        let mut repo = cut.open();
        cut.0.cut.set(Some((write, 120)));
        assert!(repo.commit_fs_root(&payload).is_err(), "write {write}");
        assert_eq!(repo.fs_root("main").unwrap(), initial);
        drop(repo);
        let mut reopened = cut.open();
        assert_eq!(reopened.fs_root("main").unwrap(), initial);
        assert_eq!(reopened.history("main").unwrap().len(), 1);
        assert_eq!(reopened.checkout(&initial).unwrap(), b"published");
        assert_eq!(
            reopened.commit_fs_root(&payload).unwrap().commit.address(),
            updated
        );
        assert_eq!(cut.open().checkout(&updated).unwrap(), payload);
    }
}

#[test]
fn failed_graph_publication_does_not_reappear_on_a_later_write() {
    let disk = Disk::blank(32);
    let old = Hash::from([1; 32]);
    let new = Hash::from([2; 32]);
    let mut repo = disk.open();
    repo.save_package_revisions(&[old]).unwrap();
    disk.0.cut.set(Some((disk.0.writes.get() + 2, 64)));
    assert_eq!(
        repo.save_package_revisions(&[new]),
        Err(BackendError::new("interrupted sector"))
    );
    assert_eq!(repo.backend().package_revisions(), Some(&[old][..]));
    repo.commit_fs_root(b"later unrelated update").unwrap();
    assert_eq!(disk.open().backend().package_revisions(), Some(&[old][..]));
    // A device reporting failure after writing the complete publication sector
    // is resolved by reading that sector back.
    disk.0.cut.set(Some((disk.0.writes.get() + 2, 512)));
    repo.save_package_revisions(&[new]).unwrap();
    assert_eq!(disk.open().backend().package_revisions(), Some(&[new][..]));
}

#[test]
fn out_of_space_preserves_committed_branch_graph_and_bytes() {
    let disk = Disk::blank(8);
    let mut repo = disk.open();
    let root = repo.commit_fs_root(b"saved").unwrap().commit.address();
    repo.save_package_revisions(&[]).unwrap();
    assert!(repo.commit_fs_root(b"no room for all records").is_err());
    assert!(repo.create_branch("full").is_err());
    assert_eq!(repo.save_package_revisions(&[root]), Err(BackendError::NoSpace));
    assert!(repo.history("full").is_err());
    let reopened = disk.open();
    assert_eq!(reopened.history("main").unwrap().len(), 1);
    assert_eq!(reopened.fs_root("main").unwrap(), root);
    assert_eq!(reopened.checkout(&root).unwrap(), b"saved");
    assert_eq!(reopened.backend().package_revisions(), Some(&[][..]));
}

#[test]
fn unrecognized_roots_and_corrupt_committed_records_are_not_initialized_over() {
    let unknown = Disk::blank(8);
    unknown.0.sectors.borrow_mut()[0][5] = 0xff;
    assert!(Repo::open(unknown.clone()).is_err());
    assert_eq!(unknown.0.writes.get(), 0);

    let disk = Disk::blank(16);
    disk.open().commit_fs_root(b"saved").unwrap();
    disk.0.sectors.borrow_mut()[2][72] ^= 1;
    let writes = disk.0.writes.get();
    assert!(Repo::open(disk.clone()).is_err());
    assert_eq!(disk.0.writes.get(), writes);

    let truncated = Disk::blank(16);
    truncated.open().commit_fs_root(b"saved").unwrap();
    truncated.0.sectors.borrow_mut().truncate(5);
    let writes = truncated.0.writes.get();
    assert!(Repo::open(truncated.clone()).is_err());
    assert_eq!(truncated.0.writes.get(), writes);
}

#[test]
fn trash_restore_purge_and_branch_delete_survive_cold_reboot() {
    use lore_store::{Error, InitMode, WorkspaceOverlay, init_branch_from_template};

    let disk = Disk::blank(256);
    let mut repo = disk.open();

    // Commit base files on main and derive 3 workspace branches
    let mut ov = WorkspaceOverlay::empty(0);
    ov.mkdir("/data", 1).unwrap();
    ov.write("/data/keep.txt", b"keep-payload", 2).unwrap();
    let _ = ov.commit(&mut repo).unwrap();

    init_branch_from_template(&mut repo, "main", "ws-keep", InitMode::SharedBase, None).unwrap();
    init_branch_from_template(&mut repo, "main", "ws-purge", InitMode::FullCopy, None).unwrap();
    init_branch_from_template(&mut repo, "main", "ws-restore", InitMode::SharedBase, None).unwrap();

    // Protected branches cannot be trashed or deleted
    assert!(matches!(repo.trash_branch("main"), Err(Error::InvalidArg(_))));
    assert!(matches!(repo.delete_branch("main"), Err(Error::InvalidArg(_))));

    // Trash all three, restore one, purge one, leave one in trash
    assert_eq!(repo.trash_branch("ws-keep").unwrap(), "trash/ws-keep");
    assert_eq!(repo.trash_branch("ws-purge").unwrap(), "trash/ws-purge");
    assert_eq!(repo.trash_branch("ws-restore").unwrap(), "trash/ws-restore");

    // Cannot directly checkout a trashed branch
    assert!(matches!(
        repo.switch_branch("trash/ws-keep"),
        Err(Error::InvalidArg(_))
    ));

    repo.restore_trash("ws-restore", "ws-back").unwrap();
    repo.purge_trash("ws-purge").unwrap();
    assert!(matches!(
        repo.purge_trash("ws-purge"),
        Err(Error::BranchNotFound { .. })
    ));

    // Re-creating a deleted branch name works cleanly before and after reboot
    init_branch_from_template(&mut repo, "main", "ws-purge", InitMode::SharedBase, None).unwrap();
    repo.delete_branch("ws-purge").unwrap();

    assert_eq!(
        repo.list_branches(),
        vec![
            String::from("main"),
            String::from("trash/ws-keep"),
            String::from("ws-back"),
        ]
    );
    drop(repo);

    // Cold reboot replay: trash/ws-keep persists, ws-back persists, ws-purge stays deleted!
    let reopened = disk.open();
    assert_eq!(reopened.current_branch(), "main");
    assert_eq!(
        reopened.list_branches(),
        vec![
            String::from("main"),
            String::from("trash/ws-keep"),
            String::from("ws-back"),
        ]
    );
    let trash_root = reopened.fs_root("trash/ws-keep").unwrap();
    let trash_ov = WorkspaceOverlay::mount(0, &reopened, trash_root).unwrap();
    assert_eq!(trash_ov.read(&reopened, "/data/keep.txt").unwrap(), b"keep-payload");
    assert!(matches!(
        reopened.fs_root("trash/ws-purge"),
        Err(Error::BranchNotFound { .. })
    ));
    assert!(matches!(
        reopened.fs_root("ws-purge"),
        Err(Error::BranchNotFound { .. })
    ));

    // Interrupted BRANCH_DELETE write leaves trash/ws-keep intact and allows clean retry
    let baseline = disk.0.sectors.borrow().clone();
    let cut = Disk::from_image(baseline);
    let mut r = cut.open();
    cut.0.cut.set(Some((1, 40)));
    assert!(r.purge_trash("ws-keep").is_err());
    drop(r);
    let mut recovered = cut.open();
    assert!(recovered.fs_root("trash/ws-keep").is_ok());
    recovered.purge_trash("ws-keep").unwrap();
    assert!(matches!(
        cut.open().fs_root("trash/ws-keep"),
        Err(Error::BranchNotFound { .. })
    ));
}
