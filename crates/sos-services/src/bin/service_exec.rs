//! service-exec —— wasm 双轨执行器（Task I，well-known pid 9，D46）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）；**映像位于共享包 cache 区**
//! （HPA 0x89200000 = 0x89000000 + 0x200000，QEMU loader 装配期装入，
//! run.sh），pm 经 process_create(源=cache 区 HPA) 运行期创建——D46
//! 「运行期从存储装载程序」路径首次打通（内核证据行见 proc.rs
//! create_process 的 cache 区分支）。
//!
//! 进程形态约束（cache 区 G 阶段只读、VS 段 R|X）：
//! - 映像区（VA 0x40000000..0x40200000）**零写入**——本进程零可变 static
//!   （.bss/.data 为空；exec_entry.S 不清 bss、栈不进映像）；
//! - 可写状态 = MM 区块（VA 0x40400000..0x40600000，pm 经 map_block 映射）：
//!   栈 0x40400000..0x40404000（16KiB，向下生长）、解释器值栈
//!   0x40404000..0x40404800（256×u64）、wasm 线性内存 0x40408000..
//!   0x40508000（64KiB = 1 页）。
//!
//! 收到 PM 的 GO 后执行内置或 VFS 提供的模块。`env.startup` 读取启动快照，
//! `env.read` 消耗本次标准输入，`env.print` 按 GO 标志写入控制台或捕获缓冲。
//! `env.vfs` 以本执行进程的身份向 VFS 发起请求。
//! `env.monotonic_ticks` 和 `env.yield_now` 转发给执行进程的时钟与调度系统调用。

#![no_std]
#![no_main]

use core::cell::RefCell;
use core::panic::PanicInfo;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

use shared::{Error, Message};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::exec_protocol::{
    EXEC_LINEAR_MEM_VA, EXEC_MODULE_MAX, EXEC_MODULE_OFF, EXEC_PARSED_MODULE_VA,
    EXEC_VALUE_STACK_VA, EXEC_WASI_SCRATCH_VA, EXEC_W_VA, GO_MAGIC, MODULE_CACHE_VA, MODULE_LEN,
    RESULT_EXEC_ERROR, RESULT_LOAD_ERROR, RESULT_MAGIC, RESULT_OK,
};
use sos_services::package_image::{boot_catalog, Carrier, DYN_PKG_SLOT_BASE, MAX_CANDIDATES};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::shell_protocol::LAST_STATUS_FAULT;
use sos_services::{quiet, syscall, wasm, wasm_wasi};

/// 解释器值栈槽数（256×u64 = 2KiB）。
const VALUE_STACK_LEN: usize = 256;
/// 线性内存大小（64KiB = wasm 1 页）。
const LINEAR_MEM_LEN: usize = 64 * 1024;

const _: () = {
    assert!(core::mem::size_of::<wasm_wasi::WasiScratch>() <= 0x1_0000);
    assert!(core::mem::size_of::<wasm::Module>() <= 0x1_0000);
    assert!(
        shared::stdout::WASM_BLOCK_OFF + shared::stdout::PAGES * 4096
            <= EXEC_WASI_SCRATCH_VA - EXEC_W_VA
    );
    assert!(EXEC_WASI_SCRATCH_VA + 0x1_0000 <= EXEC_PARSED_MODULE_VA);
    assert!(EXEC_PARSED_MODULE_VA + 0x1_0000 <= EXEC_W_VA + shared::stdin::BLOCK_OFF);
};

/// 服务入口（exec_entry.S 设置栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[service-exec] boot at VA 0x40000000\n");
    }

    let mut msg = Message::new();
    let custom_len: usize;
    let package_id: u32;
    let capture: bool;
    let input_len: usize;
    loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        let sender = unsafe { core::ptr::read_volatile(&msg.sender) };
        if err == Error::Success && sender as usize == PM_PID && magic == GO_MAGIC {
            custom_len =
                unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(4) as *const u32) }
                    as usize;
            let flags =
                unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(8) as *const u32) };
            capture = flags & shared::stdout::CAPTURE != 0;
            input_len = unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(12) as *const u32) } as usize;
            package_id = unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(16) as *const u32) };
            break;
        }
    }

    let module_buf = if package_id != 0 {
        let slot = (package_id - 1) as usize;
        if slot < DYN_PKG_SLOT_BASE {
            boot_catalog()
                .and_then(|catalog| catalog.get(slot))
                .filter(|pkg| matches!(pkg.carrier, Carrier::Wasm) && pkg.image.len() == custom_len)
                .map(|pkg| pkg.image)
        } else if slot < MAX_CANDIDATES && custom_len > 0 && custom_len <= EXEC_MODULE_MAX {
            Some(unsafe {
                core::slice::from_raw_parts((EXEC_W_VA + EXEC_MODULE_OFF) as *const u8, custom_len)
            })
        } else {
            None
        }
    } else if custom_len == 0 {
        Some(unsafe { core::slice::from_raw_parts(MODULE_CACHE_VA as *const u8, MODULE_LEN) })
    } else if custom_len <= EXEC_MODULE_MAX {
        Some(unsafe { core::slice::from_raw_parts((EXEC_W_VA + EXEC_MODULE_OFF) as *const u8, custom_len) })
    } else {
        None
    };

    let (result, print_count) = match module_buf {
        Some(module) => execute_module(module, capture, input_len),
        None => (Err(wasm::RunError::Load(wasm::Error::Malformed)), 0),
    };
    let (kind, instruction_count, status) = match result {
        Ok(run) => (RESULT_OK, run.instructions, run.status),
        Err(wasm::RunError::Load(_)) => (RESULT_LOAD_ERROR, 0, LAST_STATUS_FAULT),
        Err(wasm::RunError::Execution(_)) => (RESULT_EXEC_ERROR, 0, LAST_STATUS_FAULT),
    };
    let mut reply = Message::new();
    reply.payload[0..4].copy_from_slice(&RESULT_MAGIC.to_le_bytes());
    reply.payload[4..8].copy_from_slice(&kind.to_le_bytes());
    reply.payload[8..16].copy_from_slice(&instruction_count.to_le_bytes());
    reply.payload[16..20].copy_from_slice(&print_count.to_le_bytes());
    let send_err = syscall::ipc_send(PM_PID, &reply);
    if send_err != Error::Success {
        putstr("[service-exec] RESULT send failed err ");
        putdec(send_err as usize);
        putstr("\n");
        loop {}
    }

    let mut req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    req.payload[4..8].copy_from_slice(&status.to_le_bytes());
    let _ = syscall::ipc_send(PM_PID, &req);
    loop {
        let err = syscall::ipc_recv(&mut msg);
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if err == Error::Success && sender as usize == PM_PID && cmd == CMD_EXIT_REQUEST {
            break;
        }
    }
    syscall::process_exit();
}

/// 解析和执行模块，保留解释器结果与已经执行的 print 次数。
fn execute_module(
    module_buf: &[u8], capture: bool, input_len: usize,
) -> (Result<wasm::Execution, wasm::RunError>, u32) {
    // 将解析元数据与 WASI 文件暂存区置于 MM 可写区块（零 .bss、不占 16KiB 栈），使用前整块清零。
    let module = unsafe {
        let ptr = EXEC_PARSED_MODULE_VA as *mut wasm::Module;
        core::ptr::write_bytes(ptr as *mut u8, 0, core::mem::size_of::<wasm::Module>());
        &mut *ptr
    };
    if let Err(e) = wasm::parse_into(module_buf, module) {
        put_exec_error("module parse failed", e);
        return (Err(wasm::RunError::Load(e)), 0);
    }
    if !quiet() {
        putstr("[service-exec] module loaded (");
        putdec(module_buf.len());
        putstr(" bytes)\n");
    }

    // 执行环境：值栈 + 线性内存位于可写区块（见模块头布局）。
    let value_stack = unsafe {
        core::slice::from_raw_parts_mut(EXEC_VALUE_STACK_VA as *mut u64, VALUE_STACK_LEN)
    };
    let linear_mem =
        unsafe { core::slice::from_raw_parts_mut(EXEC_LINEAR_MEM_VA as *mut u8, LINEAR_MEM_LEN) };
    // 线性内存清零（区块为池复用，残留内容不参与执行；清零保证确定性）。
    for b in linear_mem.iter_mut() {
        *b = 0;
    }
    let wasi_scratch = unsafe {
        let ptr = EXEC_WASI_SCRATCH_VA as *mut wasm_wasi::WasiScratch;
        core::ptr::write_bytes(
            ptr as *mut u8,
            0,
            core::mem::size_of::<wasm_wasi::WasiScratch>(),
        );
        &mut *ptr
    };

    let mut print_count = 0u32;
    // PM 在 GO 前写入快照。快照、模块、线性内存位于执行器 W 块的不同区域。
    let startup = unsafe {
        &*((EXEC_W_VA + shared::startup::WASM_BLOCK_OFF) as *const [u8; shared::startup::SIZE])
    };
    // PM 在 GO 前初始化输出区，收到 RESULT 后才读取。此区域在 guest 线性内存之外。
    let mut output = capture.then(|| unsafe {
        &mut *((EXEC_W_VA + shared::stdout::WASM_BLOCK_OFF) as *mut shared::stdout::Output)
    });
    if input_len > shared::stdin::CAPACITY {
        let err = wasm::Error::Malformed;
        put_exec_error("invalid stdin length", err);
        return (Err(wasm::RunError::Load(err)), 0);
    }
    // PM 在 GO 前写入这段字节，当前执行期间保持只读。
    let input = unsafe {
        core::slice::from_raw_parts((EXEC_W_VA + shared::stdin::BLOCK_OFF) as *const u8, input_len)
    };
    let client = RefCell::new(sos_services::app_vfs::Client::new());
    let mut wasi_fds = &client;
    let result = wasm::run_app_with_wasi(
        module,
        module_buf,
        value_stack,
        linear_mem,
        startup,
        input,
        wasi_scratch,
        &mut wasi_fds,
        wasm::AppHost {
            vfs: &mut |op, path, data| {
                let mut c = client.borrow_mut();
                match op {
                    shared::app_fs::READ => c.read(path, data),
                    shared::app_fs::WRITE => c.write(path, data),
                    shared::app_fs::LIST => c.list(path, data),
                    shared::app_fs::SET_SYNC_CLASS => {
                        let Some(&class) = data.first() else {
                            return Err(shared::app_fs::INVALID);
                        };
                        if data.len() != 1 || class > shared::app_fs::SYNC_CLASS_LOCAL_ONLY as u8 {
                            Err(shared::app_fs::INVALID)
                        } else {
                            c.set_sync_class(path, class != 0).map(|()| 0)
                        }
                    }
                    shared::app_fs::GET_SYNC_CLASS => c.get_sync_class(path).map(usize::from),
                    _ => Err(shared::app_fs::INVALID),
                }
            },
            print: &mut |byte| {
                print_count += 1;
                if let Some(dest) = output.as_deref_mut() {
                    dest.append(core::slice::from_ref(&byte));
                } else {
                    syscall::putchar(byte);
                }
            },
            monotonic_ticks: &mut syscall::time,
            yield_now: &mut syscall::yield_now,
            ws_send: &mut syscall::ws_send,
            ws_recv: &mut syscall::ws_recv,
        },
    );

    match result {
        Ok(run) if !capture => {
            putstr("\nwasm: executed ");
            putdec(run.instructions as usize);
            putstr(" instructions, ");
            putdec(print_count as usize);
            putstr(" host prints\n");
        }
        Ok(_) => {}
        Err(wasm::RunError::Load(e) | wasm::RunError::Execution(e)) => put_exec_error("interpreter error", e),
    }
    (result, print_count)
}

/// 结构化错误诊断（解析失败/非法指令/栈溢出 → 诊断 + 退出协议，不静默）。
fn put_exec_error(prefix: &str, e: wasm::Error) {
    let (name, a, b) = e.describe();
    putstr("[sos-services] service-exec: ");
    putstr(prefix);
    putstr(": ");
    putstr(name);
    if a != 0 || b != 0 {
        putstr(" (");
        putdec(a);
        putstr(", offset 0x");
        puthex(b);
        putstr(")");
    }
    putstr(" — diagnosed, exiting via pm protocol (not silent)\n");
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-exec PANIC: ");
    if let Some(location) = info.location() {
        putstr(location.file());
        putstr(":");
        putdec(location.line() as usize);
    } else {
        putstr("unknown location");
    }
    putstr(" — spin (visible via watchdog)\n");
    loop {}
}
