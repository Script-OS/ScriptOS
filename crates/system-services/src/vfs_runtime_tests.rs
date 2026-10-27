use super::*;
use alloc::collections::BTreeMap;

#[derive(Default)]
struct MemoryStore {
    objects: BTreeMap<ObjectId, Vec<u8>>,
    refs: BTreeMap<ObjectId, Reference>,
    sequence: u64,
    lose_reply: bool,
}
impl Store for MemoryStore {
    type Error = ();
    fn read(&mut self, id: ObjectId, output: &mut [u8]) -> Result<usize, ()> {
        let bytes = self.objects.get(&id).ok_or(())?;
        if output.len() < bytes.len() {
            return Err(());
        }
        output[..bytes.len()].copy_from_slice(bytes);
        Ok(bytes.len())
    }
    fn put(&mut self, bytes: &[u8]) -> Result<ObjectId, ()> {
        let id = object_id(bytes);
        self.objects.insert(id, bytes.to_vec());
        Ok(id)
    }
}
impl BranchStore for MemoryStore {
    fn read_ref(&mut self, key: ObjectId) -> Result<Option<Reference>, ()> {
        Ok(self.refs.get(&key).copied())
    }
    fn publish(
        &mut self,
        key: ObjectId,
        expected: Option<Reference>,
        desired: ObjectId,
    ) -> Result<Option<Reference>, ()> {
        if self.refs.get(&key).copied() != expected {
            return Ok(None);
        }
        self.sequence += 1;
        let reference = Reference {
            object: desired,
            sequence: self.sequence,
        };
        self.refs.insert(key, reference);
        if core::mem::take(&mut self.lose_reply) {
            Err(())
        } else {
            Ok(Some(reference))
        }
    }
}
fn scope() -> Scope {
    Scope {
        kind: wire::ScopeKind::User,
        workspace: 2,
        user: 7,
        package: [0; 32],
    }
}

#[test]
fn durable_file_lifecycle_sparse_truncate_and_retained_file_id() {
    let mut store = MemoryStore::default();
    let mut branch = Branch::recover(&mut store, scope(), 1).unwrap();
    let directory = branch
        .create(&mut store, 0, b"docs", InodeKind::Directory, b"")
        .unwrap();
    let file = branch
        .create(&mut store, directory, b"a", InodeKind::File, b"old")
        .unwrap();
    let mut bytes = [0xcc; 32];
    assert_eq!(branch.read(&mut store, file, 0, &mut bytes).unwrap(), 3);
    assert_eq!(&bytes[..3], b"old");
    assert_eq!(
        branch.write_unit(&mut store, file, 8195, b"new").unwrap(),
        3
    );
    let mut bytes = vec![0xcc; 8200];
    assert_eq!(branch.read(&mut store, file, 0, &mut bytes).unwrap(), 8198);
    assert_eq!(&bytes[..3], b"old");
    assert!(bytes[3..8195].iter().all(|b| *b == 0));
    assert_eq!(&bytes[8195..8198], b"new");
    branch
        .rename(&mut store, directory, b"a", 0, b"renamed", &[])
        .unwrap();
    assert!(matches!(
        branch.lookup(&mut store, directory, b"a"),
        Err(Error::NotFound)
    ));
    assert_eq!(branch.lookup(&mut store, 0, b"renamed").unwrap(), file);
    branch.truncate(&mut store, file, 8196).unwrap();
    branch.truncate(&mut store, file, 12288).unwrap();
    let mut tail = vec![0xcc; 4100];
    assert_eq!(
        branch.read(&mut store, file, 8192, &mut tail).unwrap(),
        4096
    );
    assert_eq!(&tail[..4], b"\0\0\0n");
    assert!(tail[4..4096].iter().all(|b| *b == 0));
    branch.truncate(&mut store, file, 2).unwrap();
    branch.truncate(&mut store, file, 600).unwrap();
    let mut bytes = [0xcc; 600];
    branch.read(&mut store, file, 0, &mut bytes).unwrap();
    assert_eq!(&bytes[..2], b"ol");
    assert!(bytes[2..].iter().all(|b| *b == 0));
    branch.unlink(&mut store, 0, b"renamed").unwrap();
    assert!(matches!(
        branch.lookup(&mut store, 0, b"renamed"),
        Err(Error::NotFound)
    ));
    assert_eq!(
        branch
            .write_unit(&mut store, file, 0, b"still open")
            .unwrap(),
        10
    );
    let mut bytes = [0; 10];
    branch.read(&mut store, file, 0, &mut bytes).unwrap();
    assert_eq!(&bytes, b"still open");
    let next = branch
        .create(&mut store, directory, b"b", InodeKind::File, b"")
        .unwrap();
    assert!(next > file);
    let recovered = Branch::recover(&mut store, scope(), 1).unwrap();
    assert_eq!(recovered.lookup(&mut store, directory, b"b").unwrap(), next);
    assert_eq!(recovered.head(), branch.head());
}

#[test]
fn lost_head_reply_requires_recovery_and_fork_keeps_original_root() {
    let mut store = MemoryStore::default();
    let mut branch = Branch::recover(&mut store, scope(), 1).unwrap();
    let file = branch
        .create(&mut store, 0, b"file", InodeKind::File, b"before")
        .unwrap();
    let old = branch.head();
    let mut fork = Branch {
        head: Head {
            branch_id: 2,
            ..old
        },
        reference: None,
        key: Branch::ref_key(scope(), 2),
        recovered: true,
    };
    fork.commit(&mut store, fork.head()).unwrap();
    store.lose_reply = true;
    assert_eq!(
        branch.write_unit(&mut store, file, 0, b"after!"),
        Err(Error::Store(()))
    );
    assert_eq!(
        branch.write_unit(&mut store, file, 0, b"retry!"),
        Err(Error::RecoveryRequired)
    );
    let recovered = Branch::recover(&mut store, scope(), 1).unwrap();
    let mut bytes = [0; 6];
    recovered.read(&mut store, file, 0, &mut bytes).unwrap();
    assert_eq!(&bytes, b"after!");
    fork.read(&mut store, file, 0, &mut bytes).unwrap();
    assert_eq!(&bytes, b"before");
    assert_eq!(fork.head().inode_root, old.inode_root);
    assert_eq!(fork.head().directory_root, old.directory_root);
}

#[test]
fn append_uses_current_head_size_and_unknown_is_not_replayed() {
    let mut store=MemoryStore::default();
    let mut branch=Branch::recover(&mut store,scope(),1).unwrap();
    let file=branch.create(&mut store,0,b"log",InodeKind::File,b"a").unwrap();
    assert_eq!(branch.append_unit(&mut store,file,b"bc").unwrap(),2);
    store.lose_reply=true;
    assert_eq!(branch.append_unit(&mut store,file,b"d"),Err(Error::Store(())));
    assert_eq!(branch.append_unit(&mut store,file,b"d"),Err(Error::RecoveryRequired));
    let recovered=Branch::recover(&mut store,scope(),1).unwrap();
    let mut bytes=[0;8];assert_eq!(recovered.read(&mut store,file,0,&mut bytes).unwrap(),4);
    assert_eq!(&bytes[..4],b"abcd");
}
