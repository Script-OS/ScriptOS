import datetime, hashlib, json, os, pathlib, re, subprocess, zipfile

ROOT = pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
OUT = ROOT / 'target/os-review-20261003/workspace-root'
OUT.mkdir(parents=True, exist_ok=True)
def sha(data): return hashlib.sha256(data).hexdigest()
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat()
def dump(name, value): (OUT/name).write_text(json.dumps(value, ensure_ascii=False, indent=2)+'\n')
def git(*args): return subprocess.check_output(['git', *args], cwd=ROOT, text=True).strip()
sources = [
 'Cargo.toml', 'Cargo.lock', 'crates/shared/Cargo.toml',
 'crates/hivebase/src/workspace.rs', 'crates/hivebase/src/alloc.rs',
 'crates/hivebase/src/lifecycle.rs', 'crates/hivebase/src/context.rs',
 'crates/hivebase/src/lib.rs', 'crates/hivebase/src/rpc.rs', 'crates/hivebase/src/mp.rs',
 'crates/hivebase/src/trap.rs', 'crates/hivebase/src/sched.rs', 'crates/hivebase/src/mmu.rs',
 'crates/apps/src/bin/ws.rs', 'crates/apps/src/bin/shell.rs', 'crates/apps/src/lib.rs',
 'crates/sos-kernel/src/trap.rs', 'crates/sos-kernel/src/console.rs',
 'crates/shared/src/lib.rs', 'crates/shared/src/identity_membership.rs',
 'crates/shared/src/assembly_data_grant.rs', 'crates/shared/src/identity_creation.rs',
 'crates/shared/tests/identity_membership.rs', 'crates/shared/tests/assembly_data_grant.rs',
 'crates/packaging/src/namespace_bindings.rs', 'crates/boot/run.sh',
 'docs/architecture/workspace/lifecycle.md', 'docs/architecture/workspace/sessions-and-switching.md',
 'docs/architecture/system-services/identity-and-credentials.md',
 'docs/architecture/lifecycle/m1-runtime-composition.md', 'docs/decisions/D137-workspace-persistent-fork.md',
 'docs/roadmap/milestones/m1.md', 'openspec/changes/poc-to-target-cutover/plan.md',
 'openspec/changes/poc-to-target-cutover/tasks.md',
]
raw = {p:(ROOT/p).read_bytes() for p in sources}
foreign = {p:sha((ROOT/p).read_bytes()) for p in git('diff','--name-only').splitlines()}
baseline={'utc':utc(),'head':git('rev-parse','HEAD'),'inputs':{p:sha(b) for p,b in raw.items()},'foreign_tracked':foreign,'index':git('diff','--cached','--name-only')}
dump('baseline.json',baseline)
with zipfile.ZipFile(OUT/'raw-inputs.zip','w',zipfile.ZIP_DEFLATED) as z:
 for p,b in raw.items(): z.writestr(p,b)
context=raw['crates/hivebase/src/context.rs'].decode()
constant_names='PAGE_TABLE_POOL_START B_CLONE_SIZE B_CLONE_START B_GUEST_SIZE B_GUEST_START B_RAMDISK_SIZE B_RAMDISK_START KERNEL_GUEST_SIZE KERNEL_GUEST_START PT_SLAB_START RAMDISK_SIZE RAMDISK_START SHARED_CACHE_SIZE SHARED_CACHE_START'.split()
constants=[]
for n in constant_names:
 m=re.search(r'pub const '+n+r': usize = [^;]+;',context)
 assert m, n
 constants.append(m.group())
header=r'''
#![allow(dead_code, unused_variables)]
extern crate shared;
use std::collections::BTreeMap;
use std::cell::RefCell;
pub fn mode_normal()->bool { true }
pub fn mode_clean()->bool { true }
pub fn hs_note()->bool { false }
#[no_mangle] static guest_w_start:u8=0;
#[no_mangle] static guest_w_end:u8=0;
mod console { pub fn putstr(_: &str){} pub fn putdec(_:usize){} pub fn puthex(_:usize){} }
mod mp { pub fn secondary_started()->usize{0} }
mod frames { pub const FRAME:usize=2*1024*1024; pub fn mark_used(_:usize,_:usize){} pub fn mark_free(_:usize,_:usize){} }
mod context {
 #[derive(Clone,Copy,Debug)] pub enum GuestState{Ready,Running{hart:u8},Dead,Done}
 impl GuestState{pub fn is_live(self)->bool{matches!(self,Self::Ready|Self::Running{..})} pub fn visible_code(self)->usize{match self{Self::Ready|Self::Running{..}=>0,Self::Dead=>1,Self::Done=>2}}}
 #[derive(Clone,Copy)] pub struct GuestContext{pub state:GuestState,pub region_start:usize,pub region_size:usize,pub prefix_size:usize,pub hgatp_root:usize,pub extra_n:u8,pub extra_hpa:[usize;16],pub name:&'static str}
 impl GuestContext{pub const fn new()->Self{Self{state:GuestState::Ready,region_start:0,region_size:0,prefix_size:0,hgatp_root:0,extra_n:0,extra_hpa:[0;16],name:""}} pub fn name_str(&self)->&str{self.name}}
 pub fn current_guest_ptr()->usize{unsafe{crate::lifecycle::ctx_mut(0).unwrap() as *mut GuestContext as usize}}
 CONSTANTS
}
mod mmu{
 thread_local!{static MAPS:std::cell::RefCell<std::collections::BTreeMap<(usize,usize),usize>>=Default::default();}
 pub unsafe fn extend_identity_map(root:usize,mid:usize,start:usize,size:usize){for off in (0..size).step_by(crate::frames::FRAME){map_frame(root,mid,start+off,start+off)}}
 pub unsafe fn map_frame(root:usize,mid:usize,gpa:usize,hpa:usize){MAPS.with(|m|{m.borrow_mut().insert((root,gpa),hpa);});}
 pub unsafe fn unmap_frame(mid:usize,gpa:usize){MAPS.with(|m|{m.borrow_mut().remove(&(mid-crate::alloc::PT_GROUP_MID_OFF,gpa));});}
 pub unsafe fn shrink_identity_map(root:usize,mid:usize,start:usize,size:usize){for off in (0..size).step_by(crate::frames::FRAME){unmap_frame(mid,start+off)}}
 pub unsafe fn build_shared_map(_:usize,_:usize,_:usize,_:usize){}
 pub unsafe fn hfence_gvma(){}
 pub fn lookup(root:usize,gpa:usize)->usize{MAPS.with(|m|*m.borrow().get(&(root,gpa)).unwrap_or(&0))}
 pub fn drop_root(root:usize){MAPS.with(|m|m.borrow_mut().retain(|(r,_),_|*r!=root))}
}
mod lifecycle{
 use crate::context::{GuestContext,GuestState};
 pub const MAX_GUESTS:usize=8;
 struct Store(std::cell::UnsafeCell<[(bool,GuestContext);8]>); unsafe impl Sync for Store{}
 static STORE:Store=Store(std::cell::UnsafeCell::new([(false,GuestContext::new());8]));
 pub unsafe fn ctx_mut(h:usize)->Option<&'static mut GuestContext>{let s=(&mut *STORE.0.get()).get_mut(h)?;if s.0{Some(&mut s.1)}else{None}}
 pub fn ctx(h:usize)->Option<GuestContext>{unsafe{ctx_mut(h).copied()}}
 pub fn fixture(name:&'static str,start:usize)->usize{install(name,start,crate::frames::FRAME)}
 fn install(name:&'static str,start:usize,size:usize)->usize{unsafe{let h=(&*STORE.0.get()).iter().position(|s|!s.0).unwrap();let(root,mid)=crate::alloc::pt_alloc().unwrap();let c=GuestContext{region_start:start,region_size:size,prefix_size:size,hgatp_root:root,name,..GuestContext::new()};(&mut *STORE.0.get())[h]=(true,c);crate::mmu::extend_identity_map(root,mid,start,size);h}}
 pub fn create(name:&'static str,size:usize,_:*const u8,_:*const u8)->Result<usize,()>{let(start,actual)=crate::alloc::region_alloc(size).map_err(|_|())?;Ok(install(name,start,actual))}
 pub fn create_workspace_b_fixture(name:&'static str)->Result<usize,()>{Ok(fixture(name,crate::context::B_GUEST_START))}
 pub fn destroy(h:usize)->Result<(),()>{unsafe{let c=ctx_mut(h).ok_or(())?;if matches!(c.state,GuestState::Running{..}){return Err(())}for i in 0..c.extra_n as usize{crate::alloc::region_free(c.extra_hpa[i],crate::frames::FRAME);}crate::alloc::region_free(c.region_start,c.region_size);crate::alloc::pt_free(c.hgatp_root);crate::mmu::drop_root(c.hgatp_root);(&mut *STORE.0.get())[h].0=false;}Ok(())}
}
'''.replace('CONSTANTS','\n'.join(constants))
tail=r'''
const M:usize=2*1024*1024;
fn dispatch(op:usize,id:usize,n:usize)->(usize,usize){workspace::ws_dispatch(op,id,n)}
fn state(id:usize)->context::GuestContext{let h=workspace::snapshot()[id];lifecycle::ctx(h).unwrap()}
fn setup(b:bool){alloc::init();alloc::region_alloc(16*1024*1024).unwrap();let h=lifecycle::fixture("A",context::KERNEL_GUEST_START);workspace::register(0,h);workspace::mark_interactive(0);if b{let h=lifecycle::fixture("B",context::B_GUEST_START);workspace::register(1,h);workspace::mark_interactive(1)}}
fn pair()->(context::GuestContext,usize){assert_eq!(dispatch(2,0,0),(0,2));assert_eq!(dispatch(2,0,0),(0,3));(state(2),state(3).region_start)}
fn main(){let case=std::env::args().nth(1).unwrap();setup(case!="clean-create");match case.as_str(){
 "clean-create"=>{let free=alloc::region_free_total();let r=dispatch(2,0,0);println!("{{\"case\":\"{}\",\"err\":{},\"id\":{},\"free_bytes\":{},\"slot_1_free\":true}}",case,r.0,r.1,free);assert_eq!(r,(9,0));}
 "present-B-create"=>{let r=dispatch(2,0,0);println!("{{\"case\":\"{}\",\"err\":{},\"id\":{}}}",case,r.0,r.1);assert_eq!(r,(0,2));}
 "switch-probe"=>{assert_eq!(dispatch(2,0,0),(0,2));let r=dispatch(5,2,0);println!("{{\"case\":\"{}\",\"err\":{},\"foreground\":{}}}",case,r.0,workspace::foreground());assert_eq!(r.0,4);assert_eq!(workspace::foreground(),0);}
 "generation-reuse"=>{assert_eq!(dispatch(2,0,0),(0,2));let before=workspace::resource_identity(2).unwrap();assert_eq!(dispatch(3,2,0).0,0);assert_eq!(dispatch(2,0,0),(0,2));let after=workspace::resource_identity(2).unwrap();println!("{{\"case\":\"{}\",\"before\":{:?},\"after\":{:?},\"distinct\":{}}}",case,format!("{:?}",before),format!("{:?}",after),before!=after);assert_ne!(before,after);}
 "scatter-append"=>{pair();assert_eq!(dispatch(7,2,1).0,0);assert_eq!(dispatch(7,2,1).0,0);let c=state(2);let valid=c.region_size==c.prefix_size+c.extra_n as usize*M;println!("{{\"case\":\"{}\",\"total_mib\":{},\"prefix_mib\":{},\"scatter\":{},\"invariant\":{}}}",case,c.region_size>>20,c.prefix_size>>20,c.extra_n,valid);assert!(valid);}
 "scatter-then-contiguous"|"scatter-shrink-reuse"=>{let(first,neighbor)=pair();assert_eq!(dispatch(7,2,1).0,0);let scatter=state(2).extra_hpa[0];assert_eq!(dispatch(3,3,0).0,0);let r=dispatch(7,2,1);let c=state(2);let valid=c.region_size==c.prefix_size+c.extra_n as usize*M;if case=="scatter-then-contiguous"{println!("{{\"case\":\"{}\",\"err\":{},\"reported_mib\":{},\"prefix_mib\":{},\"scatter\":{},\"invariant\":{},\"old_scatter_gpa\":{},\"old_scatter_hpa\":{},\"new_tail_gpa\":{},\"new_tail_hpa\":{}}}",case,r.0,r.1>>20,c.prefix_size>>20,c.extra_n,valid,first.region_start+M,mmu::lookup(c.hgatp_root,first.region_start+M),first.region_start+2*M,mmu::lookup(c.hgatp_root,first.region_start+2*M));assert!(!valid);}else{let s=dispatch(9,2,1);let after=state(2);let stale=mmu::lookup(after.hgatp_root,first.region_start+M);let(reused,_)=alloc::region_alloc(M).unwrap();println!("{{\"case\":\"{}\",\"shrink_err\":{},\"reported_mib\":{},\"prefix_mib\":{},\"scatter\":{},\"stale_mapping_hpa\":{},\"reallocated_hpa\":{},\"mapping_points_to_reused\":{}}}",case,s.0,s.1>>20,after.prefix_size>>20,after.extra_n,stale,reused,stale==reused);assert_eq!(stale,scatter);assert_eq!(stale,reused);}}
 "restart-lower-hole"=>{pair();let before=state(3).region_start;assert_eq!(dispatch(3,2,0).0,0);let r=dispatch(4,3,0);let after=state(r.1).region_start;println!("{{\"case\":\"{}\",\"requested_id\":3,\"err\":{},\"returned_id\":{},\"before_hpa\":{},\"after_hpa\":{},\"same_hpa\":{}}}",case,r.0,r.1,before,after,before==after);}
 _=>panic!("unknown case")}}
'''
observer=header+'\nmod alloc {\n'+raw['crates/hivebase/src/alloc.rs'].decode()+'\n}\nmod workspace {\n'+raw['crates/hivebase/src/workspace.rs'].decode()+'\n}\n'+tail
(OUT/'observer.rs').write_text(observer)
dump('observer-construction.json',{'embedded_exact_sources':['crates/hivebase/src/alloc.rs','crates/hivebase/src/workspace.rs'],'constant_source':'crates/hivebase/src/context.rs','constants':constant_names,'mode':'unchanged workspace/allocator source embedded in isolated host harness; modeled lifecycle/frame-accounting/page-table/hfence/console dependencies; not guest/real MMU','observer_sha256':sha(observer.encode())})
rustc=pathlib.Path('/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc')
rlibs=list((ROOT/'target/os-review-20261003/workspace-shared-cargo/aarch64-apple-darwin/debug/deps').glob('libshared-*.rlib'))
assert len(rlibs)==1,rlibs
commands=[]
def run(label,argv):
 before={p:sha((ROOT/p).read_bytes()) for p in sources}
 start=utc(); r=subprocess.run([str(a) for a in argv],cwd=ROOT,capture_output=True,text=True)
 (OUT/(label+'.stdout')).write_text(r.stdout);(OUT/(label+'.stderr')).write_text(r.stderr)
 after={p:sha((ROOT/p).read_bytes()) for p in sources}
 commands.append({'label':label,'argv':[str(a) for a in argv],'started_utc':start,'ended_utc':utc(),'returncode':r.returncode,'inputs_stable':before==after==baseline['inputs'],'stdout':label+'.stdout','stderr':label+'.stderr'})
 dump('commands.json',commands)
 if r.returncode: print(r.stderr);raise SystemExit(r.returncode)
 return r.stdout
run('link',[rustc,'--edition=2021','--target','aarch64-apple-darwin',OUT/'observer.rs','--extern','shared='+str(rlibs[0]),'-o',OUT/'observer'])
dump('link-input.json',{'rlib_path':str(rlibs[0]),'rlib_sha256':sha(rlibs[0].read_bytes()),'binary_sha256':sha((OUT/'observer').read_bytes())})
cases=['clean-create','present-B-create','switch-probe','generation-reuse','scatter-append','scatter-then-contiguous','scatter-shrink-reuse','restart-lower-hole']
observations=[json.loads(run(c,[OUT/'observer',c])) for c in cases]
dump('observations.json',observations)
print(json.dumps(observations,ensure_ascii=False))
