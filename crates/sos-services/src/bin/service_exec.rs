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
//! 行为：等 pm 的 GO → 从 cache VA 0x89400000 直读 wasm 测试模块（内核
//! 共享中间表 U=1 R 只读映射——运行期装载数据路径）→ 解析（结构化错误
//! 诊断，不静默）→ 解释执行（import print 经**真实 print syscall** 桥接 =
//! libos 雏形）→ 断言指令数/print 计数精确值 → 打印 I OK → 结果回报 pm
//! → pm 退出协议（exit_request → 批准 → 内核 exit）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

global_asm!(include_str!("../../exec_entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::exec_protocol::{
    EXEC_LINEAR_MEM_VA, EXEC_VALUE_STACK_VA, EXPECTED_INSTRUCTIONS, EXPECTED_PRINTS, GO_MAGIC,
    MODULE_CACHE_VA, MODULE_LEN, RESULT_MAGIC,
};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::{syscall, wasm};

/// 解释器值栈槽数（256×u64 = 2KiB）。
const VALUE_STACK_LEN: usize = 256;
/// 线性内存大小（64KiB = wasm 1 页）。
const LINEAR_MEM_LEN: usize = 64 * 1024;

/// 服务入口（exec_entry.S 设置栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-exec: boot at VA 0x40000000 (pid 9, well-known exec; image from package cache region 0x89000000+0x200000, perm R|X, D46)\n");

    // 等 pm 的 GO（创建 + 可写块映射后发送；GO 到达即映射已就位）。
    // payload 经 volatile 读取：内核在 ecall 期间写入 recv 缓冲，编译器对
    // 跨 ecall 的普通载荷读存在 layout 敏感的 O2 误调度（见 service_pm
    // payload_u32 注释——Task I 实测同病类），volatile 强制真实加载。
    let mut msg = Message::new();
    loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == GO_MAGIC {
            break;
        }
    }
    putstr("[sos-services] service-exec: go received — loading wasm module from package cache VA 0x89400000 (shared U=1 read-only mapping)\n");

    // 模块缓冲：cache VA 直读（精确 MODULE_LEN 字节；run.sh 生成的模块）。
    let module_buf: &[u8] =
        unsafe { core::slice::from_raw_parts(MODULE_CACHE_VA as *const u8, MODULE_LEN) };

    let (result, instruction_count, print_count) = execute_module(module_buf);

    // 结果回报 pm（payload：[0..4]=magic、[4..8]=err（0=成功）、
    // [8..16]=N、[16..20]=print 调用数）。
    let mut reply = Message::new();
    reply.payload[0..4].copy_from_slice(&RESULT_MAGIC.to_le_bytes());
    reply.payload[4..8].copy_from_slice(&(if result.is_ok() { 0u32 } else { 1u32 }).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&instruction_count.to_le_bytes());
    reply.payload[16..20].copy_from_slice(&print_count.to_le_bytes());
    let send_err = syscall::ipc_send(PM_PID, &reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-exec: RESULT send failed err ");
        putdec(send_err as usize);
        putstr(" — spin (visible via watchdog)\n");
        loop {}
    }

    // pm 退出协议（D43）：exit_request → 批准 → 内核 exit。
    let mut req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let send_err = syscall::ipc_send(PM_PID, &req);
    putstr("[sos-services] service-exec: exit_request sent to service-pm (pid 1), err ");
    putdec(send_err as usize);
    putstr("\n");
    loop {
        let err = syscall::ipc_recv(&mut msg);
        // sender/命令均 volatile 判别（理由见 GO 等待注释）。
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if err == Error::Success && sender as usize == PM_PID && cmd == CMD_EXIT_REQUEST {
            break;
        }
    }
    putstr("[sos-services] service-exec: exit granted by service-pm — kernel exit (pm protocol final step)\n");
    syscall::process_exit();
}

/// 解析 + 执行模块 → (结果, 指令数, print 调用数)。
fn execute_module(module_buf: &[u8]) -> (Result<(), wasm::Error>, u64, u32) {
    let module = match wasm::parse(module_buf) {
        Ok(m) => m,
        Err(e) => {
            put_exec_error("module parse failed", e);
            return (Err(e), 0, 0);
        }
    };
    putstr("[sos-services] service-exec: module loaded from package cache VA 0x89400000 (");
    putdec(MODULE_LEN);
    putstr(" bytes; sections: type=");
    putdec(module.n_types);
    putstr(" import=");
    putdec(module.n_imports);
    putstr(" function=");
    putdec(module.n_funcs - module.n_imports);
    putstr(" memory=");
    putdec(if module.mem_pages_min > 0 { 1 } else { 0 });
    putstr(" export=");
    putdec(module.n_exports);
    putstr(" code=");
    putdec(module.n_code);
    putstr(" data=");
    putdec(module.n_data);
    putstr(") — runtime load from shared read-only package cache\n");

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

    let mut print_count = 0u32;
    let result = wasm::run(&module, module_buf, value_stack, linear_mem, |idx, args| {
        // ---- import 桥接（D46 libos 雏形语义）----
        // wasm 模块的 import 经本闭包映射到 SoS 系统调用：env.print(i32) →
        // SYSCALL_PRINT（a7=1）经既有 VU ecall 路径进入内核 trap 分发，与
        // 任何原生进程的 print 完全相同。libos 雏形 = import 名/签名到真实
        // syscall 编号的桥接表（本 MVP 单 import print；扩展面 = 桥接表按
        // import 名路由，见 Deferred Concerns）。
        debug_assert!(idx == 0);
        print_count += 1;
        let c = (args[0] as u32) as u8;
        syscall::putchar(c);
        None
    });

    match result {
        Ok(n) => {
            if n != EXPECTED_INSTRUCTIONS || print_count != EXPECTED_PRINTS {
                putstr("[sos-services] service-exec: PANIC: execution mismatch (N=");
                putdec(n as usize);
                putstr(", expected ");
                putdec(EXPECTED_INSTRUCTIONS as usize);
                putstr("; prints=");
                putdec(print_count as usize);
                putstr("), spin\n");
                loop {}
            }
            putstr("[sos-services] I OK: wasm app executed ");
            putdec(n as usize);
            putstr(" instructions, syscall roundtrip via import print\n");
            (Ok(()), n, print_count)
        }
        Err(e) => {
            put_exec_error("interpreter error", e);
            (Err(e), 0, print_count)
        }
    }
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
