//! Audit only: invokes unmodified original producers; no guest execution or signing.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool,AtomicUsize,Ordering};
use crate::{kernel_elf::{build_kernel_elf_artifact,KernelElfBuildPolicy},root_elf::{build_root_elf_artifact,RootElfBuildPolicy}};
use shared::{boot_kernel::KernelBootstrapPlanView,boot_root::RootImagePlanView,startup_abi::EntryContractId};
static TRACK:AtomicBool=AtomicBool::new(false);
static MAX:AtomicUsize=AtomicUsize::new(0);
static CALLS:AtomicUsize=AtomicUsize::new(0);
struct AuditAllocator;
unsafe impl GlobalAlloc for AuditAllocator {
 unsafe fn alloc(&self,l:Layout)->*mut u8 {record(l.size());System.alloc(l)}
 unsafe fn alloc_zeroed(&self,l:Layout)->*mut u8 {record(l.size());System.alloc_zeroed(l)}
 unsafe fn dealloc(&self,p:*mut u8,l:Layout){System.dealloc(p,l)}
 unsafe fn realloc(&self,p:*mut u8,l:Layout,n:usize)->*mut u8{record(n);System.realloc(p,l,n)}
}
fn record(n:usize){if TRACK.load(Ordering::Relaxed){MAX.fetch_max(n,Ordering::Relaxed);CALLS.fetch_add(1,Ordering::Relaxed);}}
#[global_allocator] static ALLOC:AuditAllocator=AuditAllocator;
fn u64at(b:&[u8],o:usize)->u64{u64::from_le_bytes(b[o..o+8].try_into().unwrap())}
fn p64(b:&mut[u8],o:usize,v:u64){b[o..o+8].copy_from_slice(&v.to_le_bytes());}
fn p32(b:&mut[u8],o:usize,v:u32){b[o..o+4].copy_from_slice(&v.to_le_bytes());}
fn p16(b:&mut[u8],o:usize,v:u16){b[o..o+2].copy_from_slice(&v.to_le_bytes());}
fn policy()->RootElfBuildPolicy{RootElfBuildPolicy{root_image_bytes_object:3,stack_bytes:65536,package_revision_digest:[0xa5;32],entry_contract:EntryContractId::new([0xc3;16]).unwrap(),driver_dma_page_count:None,raw_store_bulk_buffer_page_count:None,raw_store_staging_page_count:0}}
fn canonical_text(b:&mut[u8]){
 let s=0xa000+64;
 p64(b,s+8,6);p64(b,s+16,0);p64(b,s+24,0x1000);p64(b,s+32,0x1000);
 p64(b,0x9000+264+8,0);p64(b,0x9000+288+8,0x1000);
}
fn cases()->Vec<(&'static str,bool,Vec<u8>)>{
 let root=crate::root_elf::tests::fixture_elf();
 let formal=crate::elf_page_template::tests::formal_fixture();
 let mut aligned=formal.clone();canonical_text(&mut aligned);
 let mut v=vec![("root-control",false,root.clone()),("formal-existing-control",true,formal.clone()),("formal-canonical-text-control",true,aligned.clone())];
 let mut b=aligned.clone();p64(&mut b,0xa000+3*64+32,15);p64(&mut b,0x9000+72+5*24+8,0x500f);v.push(("formal-got-end-unaligned",true,b));
 let mut b=aligned.clone();p64(&mut b,0xa000+4*64+32,15);p64(&mut b,0x9000+72+7*24+8,0x600f);v.push(("formal-data-end-unaligned",true,b));
 let mut b=aligned.clone();p64(&mut b,0xa000+3*64+16,0x5001);p64(&mut b,0xa000+3*64+24,0x6001);p64(&mut b,0xa000+3*64+48,1);p64(&mut b,0x9000+72+4*24+8,0x5001);p64(&mut b,0x9000+72+5*24+8,0x5011);p64(&mut b,0x6001,0x1800);v.push(("formal-got-start-unaligned",true,b));
 for (name,delta) in [("formal-rela-aligned-shift-control",8u64),("formal-rela-unaligned",1u64)]{
  let mut b=aligned.clone();let records=b[0x4000..0x4018].to_vec();b[0x4000+delta as usize..0x4018+delta as usize].copy_from_slice(&records);
  p64(&mut b,0xa000+2*64+16,0x3000+delta);p64(&mut b,0xa000+2*64+24,0x4000+delta);p64(&mut b,0x9000+72+2*24+8,0x3000+delta);p64(&mut b,0x9000+72+3*24+8,0x3018+delta);p64(&mut b,0x2800+120,0x3000+delta);v.push((name,true,b));
 }
 let mut b=aligned.clone();p64(&mut b,0xa000+4*64+32,7);p64(&mut b,0x9000+72+7*24+8,0x6007);v.push(("formal-short-target-control",true,b));
 let mut b=root.clone();p64(&mut b,24,2);p64(&mut b,64+32,2);v.push(("root-entry-zero-tail",false,b));
 let mut b=root.clone();p64(&mut b,24,1);v.push(("root-entry-odd-control",false,b));
 let mut b=root.clone();p64(&mut b,64+56+40,64*1024*1024+4096);p64(&mut b,64+2*56+16,64*1024*1024+8192);p64(&mut b,64+2*56+24,64*1024*1024+8192);v.push(("root-known-memory-ceiling",false,b));
 let count=shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS-1;
 let mut b=vec![0u8;0x2000];b[..64].copy_from_slice(&root[..64]);p16(&mut b,56,(count+1) as u16);
 for i in 0..count{let p=64+i*56;p32(&mut b,p,1);p32(&mut b,p+4,if i==0{5}else{4});p64(&mut b,p+8,0x1000);p64(&mut b,p+16,(i as u64)*4096);p64(&mut b,p+24,(i as u64)*4096);p64(&mut b,p+32,2);p64(&mut b,p+40,4096);p64(&mut b,p+48,4096);}
 let p=64+count*56;p32(&mut b,p,0x6474e551);p32(&mut b,p+4,6);b[0x1000..0x1002].copy_from_slice(&[1,0]);v.push(("root-known-count-ceiling",false,b));
 v
}
#[test]
fn observe_original_boot_elf_producers(){
 let directory=std::path::PathBuf::from(std::env::var("SCRIPTOS_BOOT_ELF_OBSERVATIONS").unwrap());std::fs::create_dir_all(&directory).unwrap();
 for (name,kernel,elf) in cases(){
  std::fs::write(directory.join(format!("{name}.elf")),&elf).unwrap();
  let bounds=if kernel{[u64at(&elf,0x9000+72+2*24+8),u64at(&elf,0x9000+72+3*24+8),u64at(&elf,0x9000+72+4*24+8),u64at(&elf,0x9000+72+5*24+8),u64at(&elf,0x9000+72+6*24+8),u64at(&elf,0x9000+72+7*24+8)]}else{[0;6]};
  MAX.store(0,Ordering::Relaxed);CALLS.store(0,Ordering::Relaxed);TRACK.store(true,Ordering::Relaxed);
  let result=if kernel{build_kernel_elf_artifact(&elf,KernelElfBuildPolicy{kernel_image_bytes_object:3,stack_bytes:65536,page_table_bytes:65536}).map(|a|(a.plan().to_vec(),a.image().to_vec())).map_err(|e|format!("{e:?}"))}else{build_root_elf_artifact(&elf,policy()).map(|a|(a.plan,a.image)).map_err(|e|format!("{e:?}"))};
  TRACK.store(false,Ordering::Relaxed);let max=MAX.load(Ordering::Relaxed);let calls=CALLS.load(Ordering::Relaxed);
  let mut image_bytes=0;let mut mappings=0;let mut entry=[0u8;2];
  let error=match result{Ok((p,i))=>{image_bytes=i.len();if kernel{let v=KernelBootstrapPlanView::parse(&p).unwrap();mappings=v.header().mapping_count;let m=v.mapping(v.header().entry_mapping_index as usize).unwrap();entry.copy_from_slice(&i[(m.source_offset+v.header().entry_offset) as usize..(m.source_offset+v.header().entry_offset) as usize+2]);v.validate_image_object(3,i.len() as u64).unwrap();}else{let v=RootImagePlanView::parse(&p).unwrap();mappings=v.header().mapping_count;let m=v.mapping(v.header().entry_mapping_index as usize).unwrap();entry.copy_from_slice(&i[(m.source_offset+v.header().entry_offset) as usize..(m.source_offset+v.header().entry_offset) as usize+2]);v.validate_image_bytes(3,&i).unwrap();}std::fs::write(directory.join(format!("{name}.plan")),p).unwrap();std::fs::write(directory.join(format!("{name}.image")),i).unwrap();String::new()},Err(e)=>e};
  println!("OBS {{\"case\":\"{}\",\"kernel\":{},\"accepted\":{},\"error\":\"{}\",\"input_bytes\":{},\"image_bytes\":{},\"mappings\":{},\"entry_prefix\":{:?},\"boundary_offsets\":{:?},\"entry_alignment_predicate\":{},\"largest_requested_allocation\":{},\"allocation_calls\":{}}}",name,kernel,error.is_empty(),error,elf.len(),image_bytes,mappings,entry,bounds,bounds.iter().all(|b|b&7==0),max,calls);
 }
}
