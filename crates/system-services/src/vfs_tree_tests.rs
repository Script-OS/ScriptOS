use super::*;
use alloc::collections::BTreeMap;

#[derive(Default)]
struct MemoryStore {
    objects: BTreeMap<ObjectId, Vec<u8>>,
    writes: usize,
    reads: usize,
}

impl Store for MemoryStore {
    type Error = ();
    fn read(&mut self, id: ObjectId, output: &mut [u8]) -> Result<usize, ()> {
        self.reads += 1;
        let bytes = self.objects.get(&id).ok_or(())?;
        if output.len() < bytes.len() {
            return Err(());
        }
        output[..bytes.len()].copy_from_slice(bytes);
        Ok(bytes.len())
    }
    fn put(&mut self, bytes: &[u8]) -> Result<ObjectId, ()> {
        self.writes += 1;
        let mut hash = blake3::Hasher::new();
        hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(bytes);
        let id = *hash.finalize().as_bytes();
        self.objects.insert(id, bytes.to_vec());
        Ok(id)
    }
}

fn tree(kind: TreeKind) -> Tree {
    Tree {
        scope: Scope {
            kind: wire::ScopeKind::User,
            workspace: 2,
            user: 7,
            package: [0; 32],
        },
        kind,
        file_id: if kind == TreeKind::Extent { 1 } else { 0 },
    }
}
fn name(index: u64) -> Vec<u8> {
    let mut value = vec![b'a'; 255];
    value[..8].copy_from_slice(&index.to_be_bytes());
    // Directory names cannot contain NUL or '/'. The first eight bytes are hex instead.
    for (at, byte) in index.to_be_bytes().iter().enumerate() {
        value[at * 2] = b'a' + (byte >> 4);
        value[at * 2 + 1] = b'a' + (byte & 15);
    }
    value
}

#[test]
fn split_path_copy_fork_and_delete_collapse() {
    let tree = tree(TreeKind::Directory);
    let mut store = MemoryStore::default();
    let mut root = EMPTY;
    for index in 0..600 {
        root = tree
            .set(
                &mut store,
                root,
                Record::Directory {
                    name: name(index),
                    file_id: index + 1,
                },
            )
            .unwrap();
    }
    let old = root;
    let old_objects = store.objects.len();
    let old_level = wire::decode_node(&store.objects[&old], tree.scope)
        .unwrap()
        .level();
    assert!(old_level >= 2);
    let writes = store.writes;
    root = tree
        .set(
            &mut store,
            root,
            Record::Directory {
                name: name(301),
                file_id: 9999,
            },
        )
        .unwrap();
    assert!(store.writes - writes <= 2 * (old_level as usize + 1) + 1);
    assert_eq!(
        tree.get(&mut store, old, &Key::Name(name(301))).unwrap(),
        Some(Record::Directory {
            name: name(301),
            file_id: 302
        })
    );
    assert_eq!(
        tree.get(&mut store, root, &Key::Name(name(301))).unwrap(),
        Some(Record::Directory {
            name: name(301),
            file_id: 9999
        })
    );
    assert!(store.objects.len() - old_objects <= old_level as usize + 1);
    let mut seen = 0;
    tree.visit(&mut store, root, |record| {
        assert_eq!(record.key(), Key::Name(name(seen)));
        seen += 1;
        true
    })
    .unwrap();
    assert_eq!(seen, 600);
    // Alternating ends exercises both sibling merge directions and root height reduction.
    for index in 0..600 {
        let remove = if index % 2 == 0 {
            index / 2
        } else {
            599 - index / 2
        };
        root = tree
            .remove(&mut store, root, &Key::Name(name(remove)))
            .unwrap();
        if index % 29 == 0 {
            let mut count = 0;
            tree.visit(&mut store, root, |_| {
                count += 1;
                true
            })
            .unwrap();
            assert_eq!(count, 599 - index);
        }
    }
    assert_eq!(root, EMPTY);
    assert!(tree
        .get(&mut store, old, &Key::Name(name(301)))
        .unwrap()
        .is_some());
}

#[test]
fn extent_ranges_cross_leaf_boundaries_and_object_scope_are_checked() {
    let tree = tree(TreeKind::Extent);
    let mut store = MemoryStore::default();
    let mut root = EMPTY;
    for index in 0..100 {
        root = tree
            .set(
                &mut store,
                root,
                Record::Extent(Extent {
                    start: index * 8192,
                    object: [9; 32],
                    object_offset: 0,
                    len: 4096,
                    hole: false,
                }),
            )
            .unwrap();
    }
    let first = tree.first(&mut store, root).unwrap();
    let branch = tree.load(&mut store, &first, None).unwrap();
    let Contents::Branch(children) = branch.contents else {
        panic!()
    };
    let Key::Number(boundary) = children[1].minimum else {
        panic!()
    };
    let writes = store.writes;
    assert!(tree
        .set(
            &mut store,
            root,
            Record::Extent(Extent {
                start: boundary - 8192,
                object: [9; 32],
                object_offset: 0,
                len: 12288,
                hole: false,
            })
        )
        .is_err());
    assert_eq!(store.writes, writes);
    let mut wrong = tree;
    wrong.scope.user = 8;
    assert!(matches!(
        wrong.get(&mut store, root, &Key::Number(0)),
        Err(Error::Format(wire::Error::Scope))
    ));
    store.objects.get_mut(&root).unwrap()[0] ^= 1;
    assert!(matches!(
        tree.get(&mut store, root, &Key::Number(0)),
        Err(Error::Object)
    ));
}
