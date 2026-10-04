#!/usr/bin/env python3
"""Compile current workspace.rs + alloc.rs in a disposable host model.

Run from any directory: python3 host-regression.py

The included Rust modules are read from the live checkout for each run. The
host model supplies only lifecycle ownership, frame accounting, page tables,
and console/mode boundaries. It models GPA -> HPA entries; it does not execute
guest instructions, hardware page-table writes, TLB fences, or multi-hart
revocation. All build products live in TemporaryDirectory and are removed.
"""
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[3]
WORKSPACE = ROOT / "crates/hivebase/src/workspace.rs"
ALLOC = ROOT / "crates/hivebase/src/alloc.rs"

MODEL = r'''#![allow(dead_code, unused_variables, unused_mut)]
extern crate self as shared;
pub mod device_gateway {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WorkspaceResourceIdentity { pub ws_id: u32, pub generation: u32 }
    impl WorkspaceResourceIdentity {
        pub const fn new(ws_id:u32,generation:u32)->Option<Self> { Some(Self{ws_id,generation}) }
    }
}
pub fn mode_normal()->bool { true }
pub fn mode_clean()->bool { false }
pub fn hs_note()->bool { false }
mod test_fail { pub static FAIL_REGION_SHRINK:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false); }
#[no_mangle] static guest_w_start:u8=0;
#[no_mangle] static guest_w_end:u8=0;
mod console { pub fn putstr(_: &str){} pub fn putdec(_:usize){} pub fn puthex(_:usize){} }
mod mp { pub fn secondary_started()->usize{0} }
mod frames {
    pub const FRAME:usize=2*1024*1024;
    pub fn mark_used(_:usize,_:usize){}
    pub fn mark_free(_:usize,_:usize){}
}
mod context {
    #[derive(Clone,Copy,Debug)] pub enum GuestState { Ready, Running{hart:u8}, Dead, Done }
    impl GuestState { pub fn is_live(self)->bool { matches!(self,Self::Ready|Self::Running{..}) }
      pub fn visible_code(self)->usize { match self { Self::Ready|Self::Running{..}=>0,Self::Dead=>1,Self::Done=>2 } } }
    #[derive(Clone,Copy)] pub struct GuestContext {
      pub state:GuestState, pub region_start:usize, pub region_size:usize,
      pub prefix_size:usize, pub hgatp_root:usize, pub extra_n:u8,
      pub extra_hpa:[usize;16], pub name:&'static str,
    }
    impl GuestContext { pub const fn new()->Self { Self{state:GuestState::Ready,region_start:0,region_size:0,prefix_size:0,hgatp_root:0,extra_n:0,extra_hpa:[0;16],name:""} }
      pub fn name_str(&self)->&str { self.name } }
    pub const B_CLONE_SIZE:usize=0x200000; pub const B_CLONE_START:usize=0x8e000000;
    pub const B_GUEST_SIZE:usize=0x2000000; pub const B_GUEST_START:usize=0x87000000;
    pub const B_RAMDISK_SIZE:usize=0x2000000; pub const B_RAMDISK_START:usize=0x8c000000;
    pub const KERNEL_GUEST_SIZE:usize=0x2000000; pub const KERNEL_GUEST_START:usize=0x85000000;
    pub const PT_SLAB_START:usize=0x81200000; pub const RAMDISK_SIZE:usize=0x2000000;
    pub const RAMDISK_START:usize=0x8a000000; pub const SHARED_CACHE_SIZE:usize=0x1000000;
    pub const SHARED_CACHE_START:usize=0x89000000;
    pub fn current_guest_ptr()->usize { usize::MAX }
}
mod mmu {
    use std::collections::BTreeMap;
    use std::cell::RefCell;
    thread_local! { static MAPS:RefCell<BTreeMap<(usize,usize),usize>>=RefCell::new(BTreeMap::new()); }
    pub unsafe fn extend_identity_map(root:usize,_mid:usize,start:usize,size:usize) { for off in (0..size).step_by(crate::frames::FRAME) { map_frame(root,0,start+off,start+off); } }
    pub unsafe fn map_frame(root:usize,_mid:usize,gpa:usize,hpa:usize) { MAPS.with(|m|{m.borrow_mut().insert((root,gpa),hpa);}); }
    pub unsafe fn unmap_frame(mid:usize,gpa:usize) { let root=mid-crate::alloc::PT_GROUP_MID_OFF; MAPS.with(|m|{m.borrow_mut().remove(&(root,gpa));}); }
    pub unsafe fn shrink_identity_map(root:usize,mid:usize,start:usize,size:usize) { for off in (0..size).step_by(crate::frames::FRAME) { unmap_frame(mid,start+off); } let _=root; }
    pub unsafe fn build_shared_map(_:usize,_:usize,_:usize,_:usize){}
    pub unsafe fn hfence_gvma(){}
    pub fn lookup(root:usize,gpa:usize)->Option<usize> { MAPS.with(|m|m.borrow().get(&(root,gpa)).copied()) }
    pub fn drop_root(root:usize) { MAPS.with(|m|m.borrow_mut().retain(|(r,_),_|*r!=root)); }
}
mod lifecycle {
    use crate::context::GuestContext;
    pub const MAX_GUESTS:usize=8;
    struct Store(std::cell::UnsafeCell<[(bool,GuestContext);MAX_GUESTS]>); unsafe impl Sync for Store{}
    static STORE:Store=Store(std::cell::UnsafeCell::new([(false,GuestContext::new());MAX_GUESTS]));
    pub unsafe fn ctx_mut(h:usize)->Option<&'static mut GuestContext> { let s=(&mut *STORE.0.get()).get_mut(h)?; if s.0 {Some(&mut s.1)} else {None} }
    pub fn ctx(h:usize)->Option<GuestContext> { unsafe{ctx_mut(h).copied()} }
    fn install(name:&'static str,start:usize,size:usize,owned:bool)->usize {
      unsafe { let h=(&*STORE.0.get()).iter().position(|s|!s.0).unwrap(); let (root,_)=crate::alloc::pt_alloc().unwrap();
        (&mut *STORE.0.get())[h]=(true,GuestContext{region_start:start,region_size:size,prefix_size:size,hgatp_root:root,name,..GuestContext::new()});
        crate::mmu::extend_identity_map(root,0,start,size); if owned {crate::frames::mark_used(start,size);} h }
    }
    pub fn fixture(name:&'static str,start:usize,size:usize)->usize { install(name,start,size,false) }
    pub fn create(name:&'static str,size:usize,_:*const u8,_:*const u8)->Result<usize,()> {
      let (start,actual)=crate::alloc::region_alloc(size).map_err(|_|())?; Ok(install(name,start,actual,true)) }
    pub fn create_workspace_b_fixture(name:&'static str)->Result<usize,()> { Ok(fixture(name,crate::context::B_GUEST_START,crate::context::B_GUEST_SIZE)) }
    pub fn destroy(h:usize)->Result<(),()> { unsafe { let c=ctx_mut(h).ok_or(())?; for i in 0..c.extra_n as usize {crate::alloc::region_free(c.extra_hpa[i],crate::frames::FRAME);}
      crate::alloc::region_free(c.region_start,c.prefix_size); crate::alloc::pt_free(c.hgatp_root); crate::mmu::drop_root(c.hgatp_root); (&mut *STORE.0.get())[h].0=false; } Ok(()) }
}
mod alloc { SOURCE_ALLOC }
mod workspace { SOURCE_WORKSPACE }
fn setup() { alloc::init(); let a=lifecycle::fixture("A",context::KERNEL_GUEST_START,context::KERNEL_GUEST_SIZE); workspace::register(0,a); workspace::mark_interactive(0);
  let b=lifecycle::fixture("B",context::B_GUEST_START,context::B_GUEST_SIZE); workspace::register(1,b); workspace::mark_interactive(1); }
fn create()->usize { let r=workspace::ws_dispatch(2,0,0); assert_eq!(r.0,0,"create: {r:?}"); r.1 }
fn ctx(id:usize)->context::GuestContext { lifecycle::ctx(workspace::snapshot()[id]).unwrap() }
fn check_layout(id:usize) { let c=ctx(id); assert_eq!(c.region_size,c.prefix_size+c.extra_n as usize*alloc::REGION_BLOCK,"size/prefix/scatter mismatch");
  for i in 0..c.prefix_size/alloc::REGION_BLOCK { assert_eq!(mmu::lookup(c.hgatp_root,c.region_start+i*alloc::REGION_BLOCK),Some(c.region_start+i*alloc::REGION_BLOCK),"prefix GPA mapping"); }
  for i in 0..c.extra_n as usize { let gpa=c.region_start+c.prefix_size+i*alloc::REGION_BLOCK; assert_eq!(mmu::lookup(c.hgatp_root,gpa),Some(c.extra_hpa[i]),"scatter GPA mapping"); } }
fn main() {
 setup(); let case=std::env::args().nth(1).unwrap();
 match case.as_str() {
  "continuous" => {let id=create(); assert_eq!(workspace::ws_dispatch(7,id,2).0,0); check_layout(id); let c=ctx(id); assert_eq!(c.prefix_size,3*alloc::REGION_BLOCK); assert_eq!(c.extra_n,0); assert_eq!(workspace::ws_dispatch(9,id,1).0,0); check_layout(id); let c=ctx(id); assert_eq!(c.prefix_size,2*alloc::REGION_BLOCK);}
  "repeated-scatter" => {alloc::region_alloc(16*1024*1024).unwrap(); let id=create(); let blocker=alloc::region_alloc(alloc::REGION_BLOCK).unwrap().0; assert_eq!(blocker,ctx(id).region_start+alloc::REGION_BLOCK); assert_eq!(workspace::ws_dispatch(7,id,1).0,0); assert_eq!(workspace::ws_dispatch(7,id,2).0,0); check_layout(id); let c=ctx(id); assert_eq!(c.prefix_size,alloc::REGION_BLOCK); assert_eq!(c.extra_n,3); assert_eq!(c.region_size,4*alloc::REGION_BLOCK);}
  "released-neighbor-grow" => {alloc::region_alloc(16*1024*1024).unwrap(); let id=create(); let other=create(); let c=ctx(id); assert_eq!(ctx(other).region_start,c.region_start+alloc::REGION_BLOCK); assert_eq!(workspace::ws_dispatch(7,id,1).0,0); assert_eq!(ctx(id).extra_n,1); assert_eq!(workspace::ws_dispatch(3,other,0).0,0); assert_eq!(workspace::ws_dispatch(7,id,1).0,0); check_layout(id); let c=ctx(id); assert_eq!(c.region_size,c.prefix_size+c.extra_n as usize*alloc::REGION_BLOCK);}
  "shrink-free-reuse" => {alloc::region_alloc(16*1024*1024).unwrap(); let id=create(); let blocker=alloc::region_alloc(alloc::REGION_BLOCK).unwrap().0; assert_eq!(blocker,ctx(id).region_start+alloc::REGION_BLOCK); assert_eq!(workspace::ws_dispatch(7,id,2).0,0); let before=ctx(id); let tail=before.extra_n as usize-1; let scatter_gpa=before.region_start+before.prefix_size+tail*alloc::REGION_BLOCK; let scatter_hpa=before.extra_hpa[tail]; assert_eq!(workspace::ws_dispatch(9,id,1).0,0); let after=ctx(id); assert_eq!(after.region_size,after.prefix_size+after.extra_n as usize*alloc::REGION_BLOCK); assert_eq!(mmu::lookup(after.hgatp_root,scatter_gpa),None); let (reused,_)=alloc::region_alloc(alloc::REGION_BLOCK).unwrap(); assert_eq!(reused,scatter_hpa); assert_eq!(mmu::lookup(after.hgatp_root,scatter_gpa),None); check_layout(id);}
  "combined-shrink-failure-atomic" => {alloc::region_alloc(16*1024*1024).unwrap(); let id=create(); assert_eq!(workspace::ws_dispatch(7,id,1).0,0); let blocker=alloc::region_alloc(alloc::REGION_BLOCK).unwrap().0; assert_eq!(blocker,ctx(id).region_start+2*alloc::REGION_BLOCK); assert_eq!(workspace::ws_dispatch(7,id,1).0,0); let before=ctx(id); assert_eq!(before.prefix_size,2*alloc::REGION_BLOCK); assert_eq!(before.extra_n,1); let root=before.hgatp_root; let scatter_gpa=before.region_start+before.prefix_size; let scatter_hpa=before.extra_hpa[0]; let prefix_gpa=before.region_start+alloc::REGION_BLOCK; let prefix_hpa=mmu::lookup(root,prefix_gpa); let free_before=alloc::region_free_total(); crate::test_fail::FAIL_REGION_SHRINK.store(true,std::sync::atomic::Ordering::SeqCst); let result=workspace::ws_dispatch(9,id,2); crate::test_fail::FAIL_REGION_SHRINK.store(false,std::sync::atomic::Ordering::SeqCst); assert_ne!(result.0,0,"injected prefix release should fail"); let after=ctx(id); assert_eq!(after.region_start,before.region_start); assert_eq!(after.region_size,before.region_size); assert_eq!(after.prefix_size,before.prefix_size); assert_eq!(after.extra_n,before.extra_n); assert_eq!(after.extra_hpa,before.extra_hpa); assert_eq!(mmu::lookup(root,scatter_gpa),Some(scatter_hpa)); assert_eq!(mmu::lookup(root,prefix_gpa),prefix_hpa); assert_eq!(alloc::region_free_total(),free_before); let allocated=alloc::region_alloc(alloc::REGION_BLOCK).unwrap().0; assert_ne!(allocated,scatter_hpa,"scatter HPA must remain in use after failed shrink"); check_layout(id);}
  "destroy-recreate" => {alloc::region_alloc(16*1024*1024).unwrap(); let id=create(); let blocker=alloc::region_alloc(alloc::REGION_BLOCK).unwrap().0; assert_eq!(blocker,ctx(id).region_start+alloc::REGION_BLOCK); assert_eq!(workspace::ws_dispatch(7,id,1).0,0); let old=ctx(id); let old_root=old.hgatp_root; let old_gpa=old.region_start+old.prefix_size; let old_hpa=old.extra_hpa[0]; assert_eq!(mmu::lookup(old_root,old_gpa),Some(old_hpa)); assert_eq!(workspace::ws_dispatch(3,id,0).0,0); assert_eq!(mmu::lookup(old_root,old_gpa),None); let new_id=create(); let new=ctx(new_id); check_layout(new_id); assert_eq!(new_id,id); assert_eq!(new.region_start,old.region_start); assert_eq!(mmu::lookup(old_root,old_gpa),None);}
  _=>panic!("unknown case")
 }
 println!("PASS {case}");
}
'''


def main() -> None:
    alloc_source = ALLOC.read_text()
    workspace_source = WORKSPACE.read_text()
    # Narrow failure injection at the real allocator API boundary. The checked
    # allocator body remains current source; only this early return is added.
    needle = "pub fn region_shrink(start: usize, extra: usize) -> Result<usize, AllocError> {"
    assert alloc_source.count(needle) == 1, "region_shrink signature changed; update the injection anchor"
    alloc_source = alloc_source.replace(
        needle,
        needle + "\n    if crate::test_fail::FAIL_REGION_SHRINK.load(std::sync::atomic::Ordering::SeqCst) { return Err(AllocError::OutOfRegion); }",
    )
    source = MODEL.replace("SOURCE_ALLOC", alloc_source).replace("SOURCE_WORKSPACE", workspace_source)
    with tempfile.TemporaryDirectory(prefix="workspace-scatter-host-") as tmp:
        tmpdir = Path(tmp)
        harness = tmpdir / "harness.rs"
        binary = tmpdir / "harness"
        harness.write_text(source)
        subprocess.run(["rustc", "--edition=2021", str(harness), "-o", str(binary)], check=True)
        for case in ("continuous", "repeated-scatter", "released-neighbor-grow", "shrink-free-reuse", "combined-shrink-failure-atomic", "destroy-recreate"):
            subprocess.run([str(binary), case], check=True)


if __name__ == "__main__":
    main()
