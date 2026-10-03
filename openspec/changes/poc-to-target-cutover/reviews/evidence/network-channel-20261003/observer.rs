// Audit observer. Links unchanged net rlib; owns every DMA/MMIO-like byte.
// No device, socket, guest, arbitrary address or remote packet is accessed.
use net::{Channel, ChannelError};
use net::virtio::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn clock() -> u64 { 200 }
fn modeled_mmio() -> [u32;128] {
    let mut mmio = [0u32;128];
    mmio[0]=MAGIC_VIRTIO;
    mmio[1]=VERSION_LEGACY;
    mmio[2]=DEVICE_ID_NET;
    mmio[0x34/4]=QUEUE_CAP as u32;
    mmio
}
fn write16(base: usize, off: usize, value: u16) {
    unsafe { (base.wrapping_add(off) as *mut u16).write_volatile(value); }
}
fn write32(base: usize, off: usize, value: u32) {
    unsafe { (base.wrapping_add(off) as *mut u32).write_volatile(value); }
}
fn read16(base: usize, off: usize) -> u16 {
    unsafe { (base.wrapping_add(off) as *const u16).read_volatile() }
}
fn read32(base: usize, off: usize) -> u32 {
    unsafe { (base.wrapping_add(off) as *const u32).read_volatile() }
}
fn completion(base: usize, id: u32, len: u32, idx: u16) {
    write32(base, USED_RX_OFF + 4, id);
    write32(base, USED_RX_OFF + 8, len);
    write16(base, USED_RX_OFF + 2, idx);
}
fn rx_case(name: &str, id: u32, len: u32, idx: u16, out_len: usize) {
    // u64 allocation supplies sufficient alignment and complete 2MiB backing.
    let mut backing = vec![0u64; 2 * 1024 * 1024 / 8];
    let va = backing.as_mut_ptr() as usize;
    let bytes = unsafe { std::slice::from_raw_parts_mut(va as *mut u8, 2 * 1024 * 1024) };
    bytes[RX_BUFS_OFF + NET_HDR_LEN] = 0x41;
    bytes[RX_BUFS_OFF + NET_HDR_LEN + 1] = 0x42;
    bytes[RX_BUFS_OFF + FRAME_BUF_SIZE] = 0xb7; // next RX slot; not descriptor 0
    bytes[TX_BUFS_OFF + NET_HDR_LEN] = 0x77; // id128 maps here after bad validation
    let mut mmio = modeled_mmio();
    let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize, va, 0x8560_0000, clock);
    ch.init().unwrap(); // modeled registers; actual unchanged setup/prefill
    completion(va, id, len, idx);
    let mut out = vec![0xcc; out_len];
    let result = catch_unwind(AssertUnwindSafe(|| ch.rx_reap(200, &mut out)));
    let status = match result {
        Ok(r) => format!("{:?}", r),
        Err(_) => "panic".to_owned(),
    };
    println!("{{\"case\":\"{}\",\"kind\":\"unchanged_net_rlib\",\"id\":{},\"reported_len\":{},\"used_idx\":{},\"out_len\":{},\"result\":\"{}\",\"first\":{},\"last\":{},\"avail_idx_after\":{},\"rx_frames_after\":{},\"rx_bytes_after\":{}}}",
        name,id,len,idx,out_len,status,out[0],out[out_len-1],read16(va,AVAIL_RX_OFF+2),ch.metrics().rx_frames,ch.metrics().rx_bytes);
}
fn tx_late_ack() {
    let mut backing = vec![0u64; 2 * 1024 * 1024 / 8];
    let va = backing.as_mut_ptr() as usize;
    let mut mmio = modeled_mmio();
    let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize,va,0x8560_0000,clock);
    ch.init().unwrap();
    let first = ch.send(&[0x41]); // no completion => bounded DeviceError
    // Completion belongs only to first submission (descriptor 0).
    write32(va,USED_TX_OFF+4,0);
    write32(va,USED_TX_OFF+8,0);
    write16(va,USED_TX_OFF+2,1);
    let second = ch.send(&[0x42]);
    println!("{{\"case\":\"tx_late_ack\",\"kind\":\"unchanged_net_rlib\",\"first\":\"{:?}\",\"second\":\"{:?}\",\"avail_idx\":{},\"device_used_idx\":{},\"completed_id\":{},\"reported_tx_frames\":{}}}",
        first,second,read16(va,AVAIL_TX_OFF+2),read16(va,USED_TX_OFF+2),read32(va,USED_TX_OFF+4),ch.metrics().tx_frames);
}
fn tx_wrong_completion() {
    let mut backing = vec![0u64; 2 * 1024 * 1024 / 8];
    let va = backing.as_mut_ptr() as usize;
    let mut mmio = modeled_mmio();
    let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize,va,0x8560_0000,clock);
    ch.init().unwrap();
    ch.tx_enqueue(&[0x41],100).unwrap();
    write32(va,USED_TX_OFF+4,127);
    write16(va,USED_TX_OFF+2,2); // two acknowledgments for one submission
    let result = ch.tx_reap();
    println!("{{\"case\":\"tx_wrong_completion\",\"kind\":\"unchanged_net_rlib\",\"result\":\"{:?}\",\"avail_idx\":{},\"device_used_idx\":2,\"completed_id\":127}}",result,read16(va,AVAIL_TX_OFF+2));
}
fn tx_reuse_after_timeouts() {
    let mut backing = vec![0u64; 2 * 1024 * 1024 / 8];
    let va = backing.as_mut_ptr() as usize;
    let mut mmio = modeled_mmio();
    let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize,va,0x8560_0000,clock);
    ch.init().unwrap();
    let mut errors = 0;
    for i in 0..=QUEUE_CAP {
        if ch.send(&[i as u8]) == Err(ChannelError::DeviceError) { errors += 1; }
    }
    let first_buffer_now = unsafe { ((va+TX_BUFS_OFF+NET_HDR_LEN) as *const u8).read_volatile() };
    println!("{{\"case\":\"tx_reuse_after_timeouts\",\"kind\":\"unchanged_net_rlib\",\"submissions\":129,\"device_used_idx\":0,\"errors\":{},\"avail_idx\":{},\"first_buffer_initial\":0,\"first_buffer_now\":{}}}",errors,read16(va,AVAIL_TX_OFF+2),first_buffer_now);
}
fn rx_notification() {
    let mut backing = vec![0u64; 2 * 1024 * 1024 / 8];
    let va = backing.as_mut_ptr() as usize;
    let mut mmio = modeled_mmio();
    let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize,va,0x8560_0000,clock);
    ch.init().unwrap();
    mmio[0x50/4] = 0xdead_beef;
    completion(va,0,11,1);
    let result = ch.recv(&mut [0u8;1]);
    ch.poll();
    println!("{{\"case\":\"rx_notification\",\"kind\":\"unchanged_net_rlib\",\"result\":\"{:?}\",\"used_flags\":{},\"avail_idx_after\":{},\"notify_before\":3735928559,\"notify_after_recv_and_poll\":{}}}",result,read16(va,USED_RX_OFF),read16(va,AVAIL_RX_OFF+2),mmio[0x50/4]);
}
fn latency_slot(id: u32) {
    let mut backing = vec![0u64; 2 * 1024 * 1024 / 8];
    let va = backing.as_mut_ptr() as usize;
    let mut mmio = modeled_mmio();
    let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize,va,0x8560_0000,clock);
    ch.init().unwrap();
    ch.tx_enqueue(&[0x41],100).unwrap();
    write16(va,USED_TX_OFF+2,1);
    write32(va,USED_TX_OFF+4,0);
    ch.tx_reap().unwrap();
    let byte = va+RX_BUFS_OFF+id as usize*FRAME_BUF_SIZE+NET_HDR_LEN;
    unsafe { (byte as *mut u8).write_volatile(0x41); }
    completion(va,id,11,1);
    let result = ch.rx_reap(200,&mut [0u8;1]);
    println!("{{\"case\":\"latency_rx_slot_{}\",\"kind\":\"unchanged_net_rlib_primitives\",\"tx_id\":0,\"rx_id\":{},\"tx_submission_time\":100,\"rx_time\":200,\"result\":\"{:?}\",\"latency_ticks\":{}}}",id,id,result,ch.metrics().latency_ticks);
}
fn dma_initialization_sequence() {
    // Source-derived reduced sequence, NOT executing service_net or its switch.
    let mut state = [0xa5u8;32];
    let supplied = 0x8560_0000u64;
    state[12..20].copy_from_slice(&supplied.to_le_bytes());
    for i in 0..0x20 { state[i]=0; }
    let after = u64::from_le_bytes(state[12..20].try_into().unwrap());
    println!("{{\"case\":\"dma_initialization_sequence\",\"kind\":\"source_derived_reduced_sequence\",\"supplied_hpa\":{},\"saved_hpa_after_clear\":{}}}",supplied,after);
}
fn main() {
    std::panic::set_hook(Box::new(|_| {})); // only id128's caught bounds panic
    rx_case("rx_valid_control",0,12,1,2);
    rx_case("rx_small_caller_buffer",0,12,1,1);
    rx_case("rx_id_narrowing",65536,12,1,2);
    rx_case("rx_id_out_of_range",128,11,1,1);
    rx_case("rx_length_crosses_descriptor",0,2049,1,2039);
    rx_case("rx_short_header",0,9,1,2);
    rx_case("rx_used_delta_exceeds_capacity",0,11,129,1);
    tx_late_ack();
    tx_wrong_completion();
    tx_reuse_after_timeouts();
    rx_notification();
    latency_slot(0);
    latency_slot(3);
    dma_initialization_sequence();
}
