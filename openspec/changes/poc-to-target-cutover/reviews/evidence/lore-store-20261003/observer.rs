//! Review-only observer linked to the unchanged workspace lore-store rlib.
//! Sector bytes and explicitly injected FsStore errors are host fixtures.
use std::{cell::{Cell,RefCell},rc::Rc};
use lore_store::{backend::{BackendError,DiskBackend,MemBackend,SectorIo,StoreBackend,LORE_DISK_MAGIC,LORE_DISK_VERSION},fs::{EntryKind,FsBackend,FsStore,TREE_MAGIC,WALK_LIMIT},hash::Hash,object::chunk_address,store::{Error,Repo}};
fn js(s:&str)->String { format!("\"{}\"",s.replace('\\',"\\\\").replace('"',"\\\"").replace('\n',"\\n").replace('\r',"\\r")) }
fn emit(case:&str, fields:Vec<(&str,String)>) {
 let mut all=vec![("case",js(case))];all.extend(fields);
 println!("{{{}}}",all.into_iter().map(|(k,v)|format!("{}:{}",js(k),v)).collect::<Vec<_>>().join(","));
}
#[derive(Clone)] struct Sectors { bytes:Rc<RefCell<Vec<[u8;512]>>>,writes:Rc<Cell<usize>> }
impl Sectors {
 fn new()->Self {Self{bytes:Rc::new(RefCell::new(vec![[0;512];4])),writes:Rc::new(Cell::new(0))}}
 fn u32(&self,off:usize,n:u32){self.bytes.borrow_mut()[0][off..off+4].copy_from_slice(&n.to_le_bytes());}
 fn u64(&self,off:usize,n:u64){self.bytes.borrow_mut()[0][off..off+8].copy_from_slice(&n.to_le_bytes());}
 fn valid(&self,claimed:bool){self.u32(0,LORE_DISK_MAGIC);self.u32(4,LORE_DISK_VERSION);self.u32(8,u32::from(claimed));}
 fn claim(&self)->u32{u32::from_le_bytes(self.bytes.borrow()[0][8..12].try_into().unwrap())}
 fn object(&self,data:&[u8],used:u64)->Hash {
  assert!(36+data.len()<=512);let address=chunk_address(data);
  let mut b=self.bytes.borrow_mut();b[1][0..4].copy_from_slice(&(data.len() as u32).to_le_bytes());b[1][4..36].copy_from_slice(address.as_bytes());b[1][36..36+data.len()].copy_from_slice(data);drop(b);
  self.u64(16,used);self.u64(32,1);self.u64(48,data.len() as u64);address
 }
}
impl SectorIo for Sectors {
 fn read(&self,lba:u64,out:&mut[u8;512])->Result<(),BackendError>{let b=self.bytes.borrow();*out=*b.get(lba as usize).ok_or(BackendError::new("observer LBA range"))?;Ok(())}
 fn write(&self,lba:u64,input:&[u8;512])->Result<(),BackendError>{let mut b=self.bytes.borrow_mut();*b.get_mut(lba as usize).ok_or(BackendError::new("observer LBA range"))?=*input;self.writes.set(self.writes.get()+1);Ok(())}
 fn sectors(&self)->u64{self.bytes.borrow().len() as u64}
}
struct FaultStore { repo:Repo<MemBackend>,fail_revision:Cell<Option<Hash>>,fail_history:Cell<bool> }
impl FaultStore {fn new()->Self{Self{repo:Repo::new(MemBackend::new()),fail_revision:Cell::new(None),fail_history:Cell::new(false)}}}
impl FsStore for FaultStore {
 fn commit_content(&mut self,b:&[u8])->Result<Hash,Error>{FsStore::commit_content(&mut self.repo,b)}
 fn checkout_content(&self,r:&Hash)->Result<Vec<u8>,Error>{if self.fail_revision.get()==Some(*r){return Err(Error::Backend(BackendError::new("observer injected checkout error")));}self.repo.checkout(r)}
 fn branch_create(&mut self,n:&str)->Result<(),Error>{self.repo.create_branch(n)}
 fn branch_switch(&mut self,n:&str)->Result<(),Error>{self.repo.switch_branch(n)}
 fn branch_revisions(&self,n:&str)->Result<Vec<Hash>,Error>{if self.fail_history.get(){return Err(Error::Backend(BackendError::new("observer injected history error")));}FsStore::branch_revisions(&self.repo,n)}
}
fn encoded_tree(path:&str,kind:EntryKind,object:Hash,size:u64)->Vec<u8>{
 let mut b=Vec::new();b.extend_from_slice(&TREE_MAGIC.to_le_bytes());b.extend_from_slice(&1u32.to_le_bytes());b.extend_from_slice(&(path.len() as u16).to_le_bytes());b.push(kind as u8);b.push(1);b.extend_from_slice(object.as_bytes());b.extend_from_slice(&size.to_le_bytes());b.extend_from_slice(&0u64.to_le_bytes());b.extend_from_slice(path.as_bytes());b
}
fn main(){let case=std::env::args().nth(1).expect("case");match case.as_str(){
 "disk-valid"|"disk-wrong-version"|"disk-unclaimed"|"disk-trailing"|"disk-used-over-bound"=>{
  let io=Sectors::new();io.valid(case!="disk-unclaimed");
  if case=="disk-wrong-version"{io.u32(4,LORE_DISK_VERSION+1);}
  let data=if case=="disk-used-over-bound"{vec![b'x';476]}else{b"abc".to_vec()};
  let used=match case.as_str(){"disk-trailing"=>40,"disk-used-over-bound"=>513,_=>39};
  let address=io.object(&data,used);let before=io.bytes.borrow().clone();
  let disk=DiskBackend::attach(io.clone(),0).expect("current attach accepts this case");
  let returned=disk.get(&address).unwrap().unwrap();assert_eq!(returned,data);assert_eq!(*io.bytes.borrow(),before);assert_eq!(io.writes.get(),0);
  emit(&case,vec![("accepted","true".into()),("claim",io.claim().to_string()),("version",if case=="disk-wrong-version"{(LORE_DISK_VERSION+1).to_string()}else{LORE_DISK_VERSION.to_string()}),("declared_used",used.to_string()),("part_bytes","512".into()),("returned_bytes",returned.len().to_string()),("writes",io.writes.get().to_string())]);
 },
 "disk-mount-failure-claim"=>{
  let io=Sectors::new();io.valid(false);io.u64(16,36);io.bytes.borrow_mut()[1][0..4].copy_from_slice(&600u32.to_le_bytes());
  let first=match DiskBackend::mount(io.clone()){Ok(_)=>panic!("expected malformed log failure"),Err(e)=>e};
  let claim_after_error=io.claim();assert_eq!(claim_after_error,1);
  let retry=DiskBackend::mount(io.clone()).unwrap();assert_eq!(retry.part(),1);
  emit(&case,vec![("first_error",js(&first.to_string())),("claim0_after_error",claim_after_error.to_string()),("retry_part",retry.part().to_string()),("writes",io.writes.get().to_string())]);
 },
 "fs-rollback-known-error"=>{
  let mut fs=FsBackend::new(FaultStore::new());fs.bootstrap().unwrap();fs.write("/base",b"base",0).unwrap();let main_tip=fs.tip();fs.snapshot("s1").unwrap();fs.write("/s1-only",b"s1",0).unwrap();
  fs.store().fail_revision.set(Some(main_tip));let error=fs.rollback("main").unwrap_err();
  let current=fs.current_branch().to_string();let store_current=fs.store().repo.current_branch().to_string();let stale_tree=fs.entries().iter().any(|e|e.path=="/s1-only");let remembered_tip_is_main=fs.tip()==main_tip;
  fs.store().fail_revision.set(None);fs.write("/later",b"later",0).unwrap();let mut reopened=FsBackend::new(fs.into_store());reopened.bootstrap().unwrap();let main_contains_s1_only=reopened.read("/s1-only").unwrap()==b"s1";
  assert_eq!(current,"main");assert_eq!(store_current,"main");assert!(stale_tree&&remembered_tip_is_main&&main_contains_s1_only);
  emit(&case,vec![("error",js(&error.to_string())),("fs_current",js(&current)),("store_current",js(&store_current)),("tree_still_has_s1_only",stale_tree.to_string()),("tip_still_main",remembered_tip_is_main.to_string()),("next_write_copies_s1_only_into_main",main_contains_s1_only.to_string())]);
 },
 "fs-rollback-unknown-error"=>{
  let mut fs=FsBackend::new(FaultStore::new());fs.write("/base",b"base",0).unwrap();fs.store_mut().branch_create("ext").unwrap();let old_tip=fs.tip();fs.store().fail_history.set(true);let error=fs.rollback("ext").unwrap_err();let current=fs.current_branch().to_string();let store_current=fs.store().repo.current_branch().to_string();let stale_tree=!fs.entries().is_empty();let target_tip_zero=fs.tip().is_zero();fs.store().fail_history.set(false);
  assert_eq!(current,"ext");assert_eq!(store_current,"ext");assert!(stale_tree&&target_tip_zero&&!old_tip.is_zero());
  emit(&case,vec![("error",js(&error.to_string())),("fs_current",js(&current)),("store_current",js(&store_current)),("tree_still_previous",stale_tree.to_string()),("target_tip_zero",target_tip_zero.to_string())]);
 },
 "tree-blob-control"|"tree-malformed-magic"=>{
  let mut fs=FsBackend::new(Repo::new(MemBackend::new()));fs.write("/base",b"base",0).unwrap();let old_tip=fs.tip();let mut b=Vec::new();b.extend_from_slice(&if case=="tree-malformed-magic"{TREE_MAGIC}else{0x01020304u32}.to_le_bytes());b.extend_from_slice(&1u32.to_le_bytes());let newer=fs.store_mut().commit_content(&b).unwrap();assert_eq!(fs.store().checkout(&newer).unwrap(),b);
  let mut reopened=FsBackend::new(fs.into_store());reopened.bootstrap().unwrap();let old_root=reopened.tip()==old_tip;assert!(old_root);assert_eq!(reopened.read("/base").unwrap(),b"base");
  emit(&case,vec![("bootstrap_ok","true".into()),("recognized_tree_magic",(case=="tree-malformed-magic").to_string()),("newer_content_hash_verified","true".into()),("silently_restores_older_root",old_root.to_string())]);
 },
 "tree-invalid-path"|"tree-orphan"=>{
  let mut repo=Repo::new(MemBackend::new());let content=repo.commit(b"x").unwrap().commit.address();
  let path=if case=="tree-invalid-path"{"/a/../hidden"}else{"/ghost/child"};let b=encoded_tree(path,EntryKind::File,content,1);let tree_tip=repo.commit(&b).unwrap().commit.address();assert_eq!(repo.checkout(&tree_tip).unwrap(),b);let mut fs=FsBackend::new(repo);fs.bootstrap().unwrap();assert_eq!(fs.tip(),tree_tip);assert_eq!(fs.entries().len(),1);
  let root_children=fs.ls("/").unwrap().len();let direct_read_ok=fs.read(path).is_ok();let parent_exists=fs.stat("/ghost").is_ok();if case=="tree-invalid-path"{assert!(!direct_read_ok);}else{assert!(direct_read_ok&&!parent_exists);}assert_eq!(root_children,0);
  emit(&case,vec![("bootstrap_ok","true".into()),("admitted_path",js(path)),("root_children",root_children.to_string()),("direct_read_ok",direct_read_ok.to_string()),("parent_exists",parent_exists.to_string())]);
 },
 "tree-file-content-root-confusion"=>{
  let mut fs=FsBackend::new(Repo::new(MemBackend::new()));fs.write("/base",b"base",0).unwrap();let old_tip=fs.tip();let payload=encoded_tree("/payload-dir",EntryKind::Dir,Hash::ZERO,0);
  fs=fs.with_tree_cap(64);let error=fs.write("/payload",&payload,0).unwrap_err();assert_eq!(error,lore_store::fs::FsError::NoSpace);assert_eq!(fs.tip(),old_tip);assert_eq!(fs.read("/base").unwrap(),b"base");assert!(fs.stat("/payload-dir").is_err());
  let repo_tip=fs.store().history("main").unwrap()[0].address();assert_eq!(fs.store().checkout(&repo_tip).unwrap(),payload);let mut reopened=FsBackend::new(fs.into_store());reopened.bootstrap().unwrap();let root_is_file_commit=reopened.tip()==repo_tip;let old_base_lost=reopened.read("/base").is_err();let payload_dir_visible=reopened.stat("/payload-dir").unwrap().0==EntryKind::Dir;assert!(root_is_file_commit&&old_base_lost&&payload_dir_visible);
  emit(&case,vec![("write_error",js(&error.to_string())),("old_fs_tip_unchanged_before_reopen","true".into()),("reopened_root_is_failed_file_content_commit",root_is_file_commit.to_string()),("old_base_lost",old_base_lost.to_string()),("payload_dir_visible",payload_dir_visible.to_string())]);
 },
 "history-content-walk-boundary"=>{
  let mut fs=FsBackend::new(Repo::new(MemBackend::new()));fs.write("/base",b"base",0).unwrap();for i in 0..129{fs.store_mut().commit_content(format!("blob-{i}").as_bytes()).unwrap();}let repo=fs.into_store();let full_count=FsStore::branch_revisions(&repo,"main").unwrap().len();let gets_before=repo.stats().gets;let mut reopened=FsBackend::new(repo);reopened.bootstrap().unwrap();let gets=reopened.store().stats().gets-gets_before;assert_eq!(full_count,131);assert_eq!(gets,131+3*WALK_LIMIT as u64);assert!(reopened.entries().is_empty());
  emit(&case,vec![("walk_limit",WALK_LIMIT.to_string()),("full_revision_count",full_count.to_string()),("bootstrap_backend_gets",gets.to_string()),("content_probes",WALK_LIMIT.to_string()),("empty_tree_by_existing_policy",reopened.entries().is_empty().to_string())]);
 },_=>panic!("unknown case")}}
