//! `sos_app::thread` —— 零堆分配 1:1 抢占式内核线程与 RISC-V `tp` TLS SDK（ADR-T10）。
//!
//! 设计不变量：
//! 1. **显式物理内存承诺（ADR-T7 零无担保 Overcommit）**：
//!    每个子线程在派生前先经 `service-mm` `CMD_THREAD_STACK` 申请独立 64 KiB 弹性栈槽
//!    （`0x4140_0000..0x4150_0000`：底部 4 KiB 未映射硬件 Guard Page + 顶部 2 页立即物化 + 13 页预承诺）；
//!    `JoinHandle::join` 在回收内核 TCB 后立即向 `service-mm` 归还该栈槽物理页与未物化承诺额度。
//! 2. **零堆分配内联闭包**：
//!    每进程静态预置 16 槽 16 字节对齐 `UserTcb`（64 字节内联闭包区 + `clear_tid` + 用户 64 位 `tp` TLS 字），
//!    无需 `GlobalAlloc` 即可安全传递捕获环境并经 RISC-V `tp` (`x4`) 寄存器实现零系统调用每线程本地存储。
//! 3. **异构指令集标签（`IsaTag`）与线程级注意力权重**：
//!    支持 `spawn_tagged(ISA_TAG_RV64V | ISA_TAG_ACCEL, ...)`、`set_isa_tag` 与 `set_weight`。

use shared::{
    Error, ThreadInfoSnap, ISA_TAG_RV64GC, THREAD_CTL_GET_INFO, THREAD_CTL_SET_ISA,
    THREAD_CTL_SET_WEIGHT,
};

use crate::ExitStatus;

/// 内联闭包捕获区最大字节数（64 字节 = 8 个 64 位机器字，零堆分配）。
pub const MAX_CLOSURE_BYTES: usize = 64;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
mod imp {
    use core::cell::UnsafeCell;
    use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

    use shared::{
        unpack_tref, Error, Message, ThreadInfoSnap, MAX_CHILD_THREAD_SLOTS, THREAD_CTL_GET_INFO,
        THREAD_CTL_SET_ISA, THREAD_CTL_SET_WEIGHT, THREAD_FLAG_CLEAR_TID,
    };
    use sos_services::mm_protocol::{
        CMD_THREAD_STACK, THREAD_STACK_OP_ALLOC, THREAD_STACK_OP_FREE,
    };
    use sos_services::pm_protocol::MM_PID;
    use sos_services::sync::rpc_lock;
    use sos_services::syscall;

    use super::MAX_CLOSURE_BYTES;
    use crate::ExitStatus;

    #[repr(C, align(16))]
    struct UserTcb {
        /// 偏移 0：绑定 `THREAD_FLAG_CLEAR_TID`，线程退出时微内核写 0 并自动唤醒该物理地址上的 Futex。
        clear_tid: AtomicU32,
        slot_idx: AtomicU32,
        /// 通过 `tp` (`x4`) 零系统调用直读直写的每线程 64 位本地槽。
        user_tls: AtomicU64,
        invoke_fn: AtomicUsize,
        payload: UnsafeCell<[u64; MAX_CLOSURE_BYTES / 8]>,
    }

    unsafe impl Sync for UserTcb {}

    impl UserTcb {
        const ZERO: Self = Self {
            clear_tid: AtomicU32::new(0),
            slot_idx: AtomicU32::new(0),
            user_tls: AtomicU64::new(0),
            invoke_fn: AtomicUsize::new(0),
            payload: UnsafeCell::new([0; MAX_CLOSURE_BYTES / 8]),
        };
    }

    static TCBS: [UserTcb; MAX_CHILD_THREAD_SLOTS] = [const { UserTcb::ZERO }; MAX_CHILD_THREAD_SLOTS];
    static MAIN_TLS: AtomicU64 = AtomicU64::new(0);

    fn mm_alloc_thread_stack() -> Result<(usize, usize), Error> {
        let _g = rpc_lock();
        let mut req = Message::new();
        req.payload[0] = CMD_THREAD_STACK;
        req.payload[1] = THREAD_STACK_OP_ALLOC;
        req.payload[2] = 0xFF;
        let serr = syscall::ipc_send(MM_PID, &req);
        if serr != Error::Success {
            return Err(serr);
        }
        loop {
            let mut rep = Message::new();
            let rerr = syscall::ipc_recv(&mut rep);
            if rerr != Error::Success {
                return Err(rerr);
            }
            if rep.sender as usize == MM_PID && rep.payload[0] == CMD_THREAD_STACK {
                let code =
                    u32::from_le_bytes([rep.payload[4], rep.payload[5], rep.payload[6], rep.payload[7]])
                        as usize;
                let err = shared::error_from_code(code);
                if err != Error::Success {
                    return Err(err);
                }
                let slot = u64::from_le_bytes(rep.payload[8..16].try_into().unwrap()) as usize;
                let stack_top = u64::from_le_bytes(rep.payload[16..24].try_into().unwrap()) as usize;
                return Ok((slot, stack_top));
            }
        }
    }

    fn mm_free_thread_stack(slot: usize) {
        let _g = rpc_lock();
        let mut req = Message::new();
        req.payload[0] = CMD_THREAD_STACK;
        req.payload[1] = THREAD_STACK_OP_FREE;
        req.payload[2] = slot as u8;
        if syscall::ipc_send(MM_PID, &req) != Error::Success {
            return;
        }
        loop {
            let mut rep = Message::new();
            if syscall::ipc_recv(&mut rep) != Error::Success {
                break;
            }
            if rep.sender as usize == MM_PID && rep.payload[0] == CMD_THREAD_STACK {
                break;
            }
        }
    }

    unsafe fn invoke_closure<F, R>(raw: *mut u8) -> u32
    where
        F: FnOnce() -> R + Send + 'static,
        R: ExitStatus + 'static,
    {
        let f = unsafe { core::ptr::read(raw as *const F) };
        f().code()
    }

    extern "C" fn thread_entry_trampoline(slot: usize) -> ! {
        let code = if slot < MAX_CHILD_THREAD_SLOTS {
            let tcb = &TCBS[slot];
            let fn_addr = tcb.invoke_fn.swap(0, Ordering::AcqRel);
            if fn_addr != 0 {
                let runner: unsafe fn(*mut u8) -> u32 = unsafe { core::mem::transmute(fn_addr) };
                unsafe { runner(tcb.payload.get() as *mut u8) }
            } else {
                255
            }
        } else {
            255
        };
        syscall::thread_exit(code)
    }

    pub struct JoinHandle {
        tref: usize,
        stack_slot: u8,
    }

    impl JoinHandle {
        #[inline]
        pub const fn tref(&self) -> usize {
            self.tref
        }

        #[inline]
        pub const fn tid(&self) -> usize {
            unpack_tref(self.tref).0
        }

        #[inline]
        pub const fn stack_slot(&self) -> u8 {
            self.stack_slot
        }

        /// 阻塞等待目标子线程退出，回收其微内核 TCB 并向 `service-mm` 归还 64 KiB 弹性栈物理页与承诺配额。
        pub fn join(self) -> Result<u32, Error> {
            let (err, status) = syscall::thread_join(self.tref);
            if err == Error::Success {
                mm_free_thread_stack(self.stack_slot as usize);
                Ok(status)
            } else {
                Err(err)
            }
        }
    }

    pub fn spawn_tagged<F, R>(isa_tag: u8, f: F) -> Result<JoinHandle, Error>
    where
        F: FnOnce() -> R + Send + 'static,
        R: ExitStatus + 'static,
    {
        if core::mem::size_of::<F>() > MAX_CLOSURE_BYTES || core::mem::align_of::<F>() > 16 {
            return Err(Error::NoSpace);
        }
        let (slot, stack_top) = mm_alloc_thread_stack()?;
        if slot >= MAX_CHILD_THREAD_SLOTS {
            mm_free_thread_stack(slot);
            return Err(Error::InvalidArg);
        }
        let tcb = &TCBS[slot];
        let payload_ptr = tcb.payload.get() as *mut F;
        unsafe {
            core::ptr::write(payload_ptr, f);
        }
        let runner: unsafe fn(*mut u8) -> u32 = invoke_closure::<F, R>;
        tcb.slot_idx.store(slot as u32, Ordering::Relaxed);
        tcb.user_tls.store(0, Ordering::Relaxed);
        tcb.clear_tid.store(1, Ordering::Relaxed);
        tcb.invoke_fn.store(runner as usize, Ordering::Release);

        let tls_tp = tcb as *const UserTcb as usize;
        let flags_and_isa = THREAD_FLAG_CLEAR_TID | ((isa_tag as usize) << 8);
        let entry_fn: extern "C" fn(usize) -> ! = thread_entry_trampoline;
        let (err, tref) = syscall::thread_spawn(
            entry_fn as usize,
            stack_top,
            tls_tp,
            slot,
            flags_and_isa,
        );
        if err != Error::Success {
            tcb.invoke_fn.store(0, Ordering::Release);
            tcb.clear_tid.store(0, Ordering::Release);
            unsafe {
                core::ptr::drop_in_place(payload_ptr);
            }
            mm_free_thread_stack(slot);
            return Err(err);
        }
        Ok(JoinHandle {
            tref,
            stack_slot: slot as u8,
        })
    }

    #[inline]
    pub fn current_tref() -> usize {
        syscall::thread_self()
    }

    #[inline]
    pub fn current_tid() -> usize {
        unpack_tref(syscall::thread_self()).0
    }

    #[inline]
    pub fn current_info() -> Result<ThreadInfoSnap, Error> {
        let (err, raw) = syscall::thread_ctl(0, THREAD_CTL_GET_INFO, 0);
        if err == Error::Success {
            Ok(ThreadInfoSnap::unpack(raw as u64))
        } else {
            Err(err)
        }
    }

    #[inline]
    pub fn thread_info(tref: usize) -> Result<ThreadInfoSnap, Error> {
        let (err, raw) = syscall::thread_ctl(tref, THREAD_CTL_GET_INFO, 0);
        if err == Error::Success {
            Ok(ThreadInfoSnap::unpack(raw as u64))
        } else {
            Err(err)
        }
    }

    #[inline]
    pub fn set_isa_tag(isa_tag: u8) -> Result<(), Error> {
        let (err, _) = syscall::thread_ctl(0, THREAD_CTL_SET_ISA, isa_tag as usize);
        if err == Error::Success {
            Ok(())
        } else {
            Err(err)
        }
    }

    #[inline]
    pub fn set_weight(weight: u16) -> Result<u16, Error> {
        let (err, eff) = syscall::thread_ctl(0, THREAD_CTL_SET_WEIGHT, weight as usize);
        if err == Error::Success {
            Ok(eff as u16)
        } else {
            Err(err)
        }
    }

    /// 零系统调用读取当前线程 RISC-V `tp` (`x4`) 寄存器原始值。
    #[inline]
    pub fn raw_tp() -> usize {
        let tp_val: usize;
        unsafe {
            core::arch::asm!(
                "mv {}, tp",
                out(reg) tp_val,
                options(nomem, nostack, preserves_flags),
            );
        }
        tp_val
    }

    fn current_tls_cell() -> &'static AtomicU64 {
        let tp = raw_tp();
        let base = TCBS.as_ptr() as usize;
        let stride = core::mem::size_of::<UserTcb>();
        let end = base + MAX_CHILD_THREAD_SLOTS * stride;
        if tp >= base && tp < end && (tp - base) % stride == 0 {
            let tcb = unsafe { &*(tp as *const UserTcb) };
            &tcb.user_tls
        } else {
            &MAIN_TLS
        }
    }

    /// 零系统调用读取当前线程专属 64 位 TLS 字（子线程经 `tp` 寻址，主线程独立静态槽）。
    #[inline]
    pub fn tls_get() -> u64 {
        current_tls_cell().load(Ordering::Relaxed)
    }

    /// 零系统调用写入当前线程专属 64 位 TLS 字。
    #[inline]
    pub fn tls_set(val: u64) {
        current_tls_cell().store(val, Ordering::Relaxed);
    }
}

#[cfg(not(target_os = "none"))]
mod imp {
    use core::cell::Cell;
    use core::sync::atomic::{AtomicU16, AtomicU8, Ordering};

    use shared::{pack_tref, unpack_tref, Error, ThreadInfoSnap, ISA_TAG_MAX, ISA_TAG_RV64GC};

    use super::MAX_CLOSURE_BYTES;
    use crate::ExitStatus;

    static NEXT_HOST_TID: AtomicU8 = AtomicU8::new(2);

    std::thread_local! {
        static HOST_TLS: Cell<u64> = const { Cell::new(0) };
        static HOST_ISA: AtomicU8 = const { AtomicU8::new(ISA_TAG_RV64GC) };
        static HOST_WEIGHT: AtomicU16 = const { AtomicU16::new(100) };
        static HOST_TREF: Cell<usize> = const { Cell::new(pack_tref(1, 1)) };
    }

    pub struct JoinHandle {
        tref: usize,
        inner: std::thread::JoinHandle<u32>,
    }

    impl JoinHandle {
        pub fn tref(&self) -> usize {
            self.tref
        }

        pub fn tid(&self) -> usize {
            unpack_tref(self.tref).0
        }

        pub fn stack_slot(&self) -> u8 {
            0
        }

        pub fn join(self) -> Result<u32, Error> {
            self.inner.join().map_err(|_| Error::Io)
        }
    }

    pub fn spawn_tagged<F, R>(isa_tag: u8, f: F) -> Result<JoinHandle, Error>
    where
        F: FnOnce() -> R + Send + 'static,
        R: ExitStatus + 'static,
    {
        if isa_tag > ISA_TAG_MAX {
            return Err(Error::InvalidArg);
        }
        if core::mem::size_of::<F>() > MAX_CLOSURE_BYTES || core::mem::align_of::<F>() > 16 {
            return Err(Error::NoSpace);
        }
        let raw_tid = NEXT_HOST_TID.fetch_add(1, Ordering::Relaxed);
        let tid = ((raw_tid as usize) % 60) + 2;
        let tref = pack_tref(tid, 1);
        let inner = std::thread::spawn(move || {
            HOST_TREF.with(|c| c.set(tref));
            HOST_ISA.with(|a| a.store(isa_tag, Ordering::Relaxed));
            f().code()
        });
        Ok(JoinHandle { tref, inner })
    }

    pub fn current_tref() -> usize {
        HOST_TREF.with(|c| c.get())
    }

    pub fn current_tid() -> usize {
        unpack_tref(current_tref()).0
    }

    pub fn current_info() -> Result<ThreadInfoSnap, Error> {
        let (tid, gen) = unpack_tref(current_tref());
        let isa_tag = HOST_ISA.with(|a| a.load(Ordering::Relaxed));
        let eff_weight = HOST_WEIGHT.with(|w| w.load(Ordering::Relaxed));
        Ok(ThreadInfoSnap {
            tid: tid as u8,
            pid: 1,
            state: shared::THREAD_STATE_RUNNING,
            isa_tag,
            eff_weight,
            tid_gen: gen,
        })
    }

    pub fn thread_info(tref: usize) -> Result<ThreadInfoSnap, Error> {
        let (tid, gen) = unpack_tref(tref);
        Ok(ThreadInfoSnap {
            tid: tid as u8,
            pid: 1,
            state: shared::THREAD_STATE_READY,
            isa_tag: ISA_TAG_RV64GC,
            eff_weight: 100,
            tid_gen: gen,
        })
    }

    pub fn set_isa_tag(isa_tag: u8) -> Result<(), Error> {
        if isa_tag > ISA_TAG_MAX {
            return Err(Error::InvalidArg);
        }
        HOST_ISA.with(|a| a.store(isa_tag, Ordering::Relaxed));
        Ok(())
    }

    pub fn set_weight(weight: u16) -> Result<u16, Error> {
        if !(shared::WEIGHT_PROC_MIN as u16..=shared::WEIGHT_PROC_MAX as u16).contains(&weight) {
            return Err(Error::InvalidArg);
        }
        HOST_WEIGHT.with(|w| w.store(weight, Ordering::Relaxed));
        Ok(weight)
    }

    pub fn raw_tp() -> usize {
        HOST_TLS.with(|c| c.as_ptr() as usize)
    }

    pub fn tls_get() -> u64 {
        HOST_TLS.with(|c| c.get())
    }

    pub fn tls_set(val: u64) {
        HOST_TLS.with(|c| c.set(val));
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
mod imp {
    use core::sync::atomic::{AtomicU64, Ordering};
    use shared::{pack_tref, Error, ThreadInfoSnap, ISA_TAG_WASM32};
    use crate::ExitStatus;

    static WASM_TLS: AtomicU64 = AtomicU64::new(0);

    pub struct JoinHandle {
        _priv: (),
    }

    impl JoinHandle {
        pub const fn tref(&self) -> usize {
            0
        }
        pub const fn tid(&self) -> usize {
            0
        }
        pub const fn stack_slot(&self) -> u8 {
            0
        }
        pub fn join(self) -> Result<u32, Error> {
            Err(Error::CapDenied)
        }
    }

    pub fn spawn_tagged<F, R>(_isa_tag: u8, _f: F) -> Result<JoinHandle, Error>
    where
        F: FnOnce() -> R + Send + 'static,
        R: ExitStatus + 'static,
    {
        // WASM 沙盒轨采用单线程线性内存 + `sos_app::coro` 协作式无栈协程模型。
        Err(Error::CapDenied)
    }

    pub const fn current_tref() -> usize {
        pack_tref(1, 1)
    }

    pub const fn current_tid() -> usize {
        1
    }

    pub fn current_info() -> Result<ThreadInfoSnap, Error> {
        Ok(ThreadInfoSnap {
            tid: 1,
            pid: 1,
            state: shared::THREAD_STATE_RUNNING,
            isa_tag: ISA_TAG_WASM32,
            eff_weight: 100,
            tid_gen: 1,
        })
    }

    pub fn thread_info(_tref: usize) -> Result<ThreadInfoSnap, Error> {
        current_info()
    }

    pub fn set_isa_tag(_isa_tag: u8) -> Result<(), Error> {
        Err(Error::CapDenied)
    }

    pub fn set_weight(_weight: u16) -> Result<u16, Error> {
        Err(Error::CapDenied)
    }

    pub const fn raw_tp() -> usize {
        0
    }

    pub fn tls_get() -> u64 {
        WASM_TLS.load(Ordering::Relaxed)
    }

    pub fn tls_set(val: u64) {
        WASM_TLS.store(val, Ordering::Relaxed);
    }
}

pub use imp::{
    current_info, current_tid, current_tref, raw_tp, set_isa_tag, set_weight, spawn_tagged,
    thread_info, tls_get, tls_set, JoinHandle,
};

/// 派生默认 `ISA_TAG_RV64GC` 1:1 抢占式子线程。
#[inline]
pub fn spawn<F, R>(f: F) -> Result<JoinHandle, Error>
where
    F: FnOnce() -> R + Send + 'static,
    R: ExitStatus + 'static,
{
    spawn_tagged(ISA_TAG_RV64GC, f)
}

/// 主动让出当前线程时间片。
#[inline]
pub fn yield_now() {
    crate::yield_now();
}

const _: () = {
    let _ = (THREAD_CTL_GET_INFO, THREAD_CTL_SET_ISA, THREAD_CTL_SET_WEIGHT);
    let _: fn() -> Result<ThreadInfoSnap, Error> = current_info;
};

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{ISA_TAG_ACCEL, ISA_TAG_RV64V};

    #[test]
    fn spawn_tagged_isolates_tls_and_returns_exit_codes() {
        tls_set(0xDEAD_BEEF);
        let h1 = spawn_tagged(ISA_TAG_RV64V, || -> u32 {
            assert_eq!(tls_get(), 0);
            tls_set(0x1111_2222);
            assert_eq!(current_info().unwrap().isa_tag, ISA_TAG_RV64V);
            assert_eq!(tls_get(), 0x1111_2222);
            41
        })
        .unwrap();
        let h2 = spawn_tagged(ISA_TAG_ACCEL, || -> u32 {
            assert_eq!(tls_get(), 0);
            tls_set(0x3333_4444);
            assert_eq!(current_info().unwrap().isa_tag, ISA_TAG_ACCEL);
            assert_eq!(tls_get(), 0x3333_4444);
            59
        })
        .unwrap();

        assert_eq!(h1.join().unwrap() + h2.join().unwrap(), 100);
        // Main thread's TLS remains untouched!
        assert_eq!(tls_get(), 0xDEAD_BEEF);
    }

    #[test]
    fn rejects_oversized_closure_cleanly_without_heap() {
        let huge = [0u8; 128];
        let res = spawn(move || -> u32 { huge[0] as u32 });
        assert!(matches!(res, Err(Error::NoSpace)));
    }
}
