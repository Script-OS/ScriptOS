#![allow(dead_code)]
use platform_host::platform::{self, PlatformInventory, RangeKind, ResourceKind};
#[path="/Users/lordcasser/workspace/projects/ScriptOS/crates/hivebase/src/frame_ledger.rs"]
mod frame_ledger;
use frame_ledger::{FrameLedger,Interval,Reservation,RES_FIRMWARE_DTB,RES_LEGACY_BOOT_DOMAIN,RES_LEGACY_IMAGE,RES_LEGACY_HIGH_GUARD};
// Exact source-derived frames::init projection. This does not execute frames::init, publish POOL,
// run a guest, or touch addresses/MMIO; FrameLedger owns only host-resident value records here.
fn project(i:&PlatformInventory)->FrameLedger{
 let mut ram=Vec::new();let mut reservations=Vec::new();
 for r in i.ranges().iter().filter(|r|r.enabled){
  let range=Interval::from_start_bytes(r.base as usize,r.bytes as usize).unwrap();
  match r.kind{RangeKind::Ram=>ram.push(range),RangeKind::ReservedRam|RangeKind::FirmwareReservation=>reservations.push(Reservation{range,reason:RES_FIRMWARE_DTB}),RangeKind::Empty|RangeKind::Mmio=>{}}
 }
 for (start,end,reason) in [(0x80000000,0x84000000,RES_LEGACY_BOOT_DOMAIN),(0x85000000,0x87000000,RES_LEGACY_IMAGE),(0x87000000,0x89000000,RES_LEGACY_IMAGE),(0x89000000,0x8e200000,RES_LEGACY_IMAGE),(0x8fe00000,0x90000000,RES_LEGACY_HIGH_GUARD)]{reservations.push(Reservation{range:Interval{start,end},reason});}
 FrameLedger::build(&ram,&reservations).unwrap()
}
fn main(){
 let args:Vec<_>=std::env::args().collect();let case=&args[1];
 if case=="adjacent-ledger-control"{
  let ram=[Interval{start:0x80000000,end:0x80200000},Interval{start:0x80200000,end:0x80400000}];
  let reservations=[Reservation{range:Interval{start:0x801ff000,end:0x80201000},reason:RES_FIRMWARE_DTB}];
  let mut ledger=FrameLedger::build(&ram,&reservations).unwrap();let s=ledger.stats();let none=ledger.allocate_at_or_above(0x80000000).is_none();
  println!("{{\"case\":{:?},\"ledger_ok\":true,\"raw_ram_bytes\":{},\"frames\":{},\"reserved\":{},\"no_free_frame\":{}}}",case,s.raw_ram_bytes,s.frames,s.reserved,none);return;
 }
 let bytes=std::fs::read(&args[2]).unwrap();
 match platform::parse_dtb(&bytes){
  Err(e)=>println!("{{\"case\":{:?},\"accepted\":false,\"error\":{:?}}}",case,format!("{:?}",e)),
  Ok(i)=>{
   let ram=i.ranges().iter().filter(|r|r.kind==RangeKind::Ram&&r.enabled).count();let mmio=i.ranges().iter().filter(|r|r.kind==RangeKind::Mmio&&r.enabled).count();
   let missing_parents=i.nodes().iter().filter(|n|n.parent.is_present()&&!i.nodes().iter().any(|p|p.id==n.parent)).count();
   print!("{{\"case\":{:?},\"accepted\":true,\"nodes\":{},\"ranges\":{},\"harts\":{},\"interrupts\":{},\"enabled_ram_ranges\":{},\"enabled_mmio_ranges\":{},\"missing_parent_records\":{}",case,i.nodes().len(),i.ranges().len(),i.harts().len(),i.interrupts().len(),ram,mmio,missing_parents);
   if args.get(3).is_some_and(|x|x=="project"){
    let uart=i.nodes().iter().find(|n|n.kind==ResourceKind::Uart).unwrap();let window=i.ranges().iter().find(|r|r.node==uart.id&&r.kind==RangeKind::Mmio).unwrap();
    let mut ledger=project(&i);let s=ledger.stats();let allocated=ledger.allocate_at_or_above(0xa0000000);let intersects=allocated.is_some_and(|a|a<(window.base+window.bytes)as usize&&(window.base as usize)<a+frame_ledger::FRAME_BYTES);let freed=allocated.is_some_and(|a|ledger.free(a));
    print!(",\"ledger_ok\":true,\"raw_ram_bytes\":{},\"frames\":{},\"reserved\":{},\"allocated_high_frame\":{},\"allocated_frame_intersects_uart\":{},\"frame_freed\":{}",s.raw_ram_bytes,s.frames,s.reserved,allocated.map_or("null".into(),|v|v.to_string()),intersects,freed);
   }
   println!("}}");
  }
 }
}
