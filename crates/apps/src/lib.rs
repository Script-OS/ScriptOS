//! `apps` —— 系统命令应用 crate（Task M1/M2，D52 第三层 ABI）。
//!
//! D52 决策 ①：系统命令集独立为应用 crate（workspace 成员）。本 crate =
//! - [`cmd`]：命令应用模板库——argv 块协议解析（argc/arg，volatile 读 +
//!   边界校验 + NUL/UTF-8 处理，越界 → `None` 不 panic）+ pm 退出协议封装
//!   （`exit_protocol()`，hello 同款：exit_request → 等 pm 批准 → 内核
//!   process_exit）+ M2 纯解析 helper（`parse_pid`/`launch_target`）+
//!   **Task Shell-app（D54）** tokenize / dispatch 分类 / resolve_path
//!   （空 arg → cwd 原样，相对 → 拼 cwd；纯函数、不依赖绝对 VA）。argv
//!   解析核心为纯逻辑（内存访问经 [`VaMem`] 注入），host 上以「可参数化
//!   VA + 假块」真实单测（边界/负向，见 tests/cmd_tests.rs）。
//! - [`client`]（Task M2）：/bin 命令 app 公共运行库——GO 等待（W 块 HPA
//!   缓存）+ IPC send/recv + volatile 载荷读 + vfs/blk/pm 请求封装
//!   （共享块数据面，禁止 IPC 消息流冒充）。仅 riscv64。
//! - `echo` + 23 个命令 bin（src/bin/*.rs）：M2 的 12 命令命令族
//!   + **W1 `ws`**（第 13）+ **D54 `shell`**（第 14）+ **M5 `wc`**（第 15）
//!   + **M6 P0** touch/pwd/clear/sleep/cmp/blake3sum/find/cp/mv（第 16–24；rm -r 扩既有 rm）。
//!
//! argv 块协议（D52；与 sos_services::shell_protocol 的 ARGV_* 常量互指，
//! 两处必须一致）：
//! - 位置：app 块内 ARGV_OFF = 0x1F000（VA 0x4001F000；app 块 = 2MiB RWX
//!   区块，checkout 只写 [0, len) 且 len ≤ 64KiB——与 argv 区不重叠，
//!   linker.ld ASSERT 静态断言布局末端 < ARGV_OFF）。
//! - 布局：|argc u32 LE|argv[0..argc] 指针（绝对 VA）u32 LE × argc|
//!   字符串区 NUL 分隔|。argv 区上限 ARGV_MAX = 1KiB、argc ≤ ARGC_MAX = 16。
//! - 写入方：pm 在 CMD_LAUNCH 之前经共享区块数据面写入（shell 块 argv
//!   字节 → pm → app 块；禁止 IPC 消息流冒充 argv）。
//! - 读取方：本 crate 的 [`cmd::argc`]/[`cmd::arg`]——目标构建直读绝对 VA
//!   （volatile 单字节——pm 经另一映射写同一 HPA，跨进程共享面 O2 纪律，
//!   同仓库 payload_u32/line_len 先例）。

#![no_std]

#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod env_ops;
#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod file_ops;
#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod file_readers;
#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod net_ops;
#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod sys_ops;
#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod text_filters;
#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod top_ops;
#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod mt_apps;
#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub mod fastfetch_ops;

/// `/bin/edit` 纯文档模型与按键解码（host 可测）+ riscv64 全屏编辑器。
pub mod edit_ops;

/// `/bin/fastfetch` 纯逻辑解析、ScriptOS 专属双色几何 Logo 与原生架构遥测排版层（host 可测）。
pub mod fastfetch_logic;

/// apps-shell 行编辑（Ctrl+A/E / 方向键 / Tab）；纯逻辑，host 可测。
pub mod line_edit;

/// 多线程 Linux 工具纯逻辑层（解析器、并行归并、BLAKE3 清单、du 格式化、零堆 LZ4 编解码，host 可测）。
pub mod mt_logic;

/// 命令应用模板库（D52 第三层 ABI：argv 块 + pm 退出协议）。
pub mod cmd {
    /// app 块链接基址（统一 VA 0x40000000，D33/D52）。
    pub const ARGV_BASE_VA: usize = 0x4000_0000;
    /// app 块内 argv 块 offset（ARGV_OFF；VA = 0x4001F000）。
    pub const ARGV_OFF: usize = 0x1_F000;
    /// argv 区上限（1KiB；含头 + 指针数组 + 字符串区）。
    pub const ARGV_MAX: usize = shared::startup::ARGV_SIZE;
    /// argc 上限（pm 写入前校验；本库读取时钳制——防御坏块）。
    pub const ARGC_MAX: usize = shared::startup::ARG_COUNT_MAX;

    /// argv 区内存读取接口（D52 host 测试接缝）：
    /// - 目标构建 = 私有 raw reader：绝对 VA 直读（单字节 volatile——跨进程
    ///   共享面 O2 纪律；字节区直切片物化）。
    /// - host 测试 = 假块切片（macOS 禁止 sub-4GiB 映射，真实内存无法
    ///   承载 u32 VA 域——经本 trait 注入同一解析语义，含成功 deref
    ///   路径，边界/NUL/UTF-8 全部真实执行）。
    pub trait VaMem {
        /// 单字节读（目标实现 = volatile 直读）。
        fn read_u8(&self, va: usize) -> u8;
        /// 字节区物化（解析层完成边界/NUL 校验后调用一次；va 起 len 字节）。
        fn read_bytes<'a>(&'a self, va: usize, len: usize) -> Option<&'a [u8]>;
    }

    /// 仅供本模块 unsafe 入口使用；ZST 本身不证明任意 VA 可读。
    struct RawVaMem;

    impl VaMem for RawVaMem {
        fn read_u8(&self, va: usize) -> u8 {
            // SAFETY：本类型只由下方 unsafe 包装入口交给解析器；调用者保证
            // 整个 argv 区映射可读且已初始化。volatile 不放宽映射/别名条件。
            unsafe { core::ptr::read_volatile(va as *const u8) }
        }

        fn read_bytes<'a>(&'a self, va: usize, len: usize) -> Option<&'a [u8]> {
            // SAFETY：解析器已检查几何边界；unsafe 包装入口的调用者保证
            // 同一 allocation、初始化、借用期间不写及映射寿命。
            Some(unsafe { core::slice::from_raw_parts(va as *const u8, len) })
        }
    }

    /// 目标直读内存实例。它是 ZST；返回借用的实际依据由 unsafe 调用者提供。
    static RAW_VA_MEM: RawVaMem = RawVaMem;

    /// u32 LE 字段读取（4 次单字节 volatile——无对齐假设：host 假块 1
    /// 对齐、真实块字段 4 对齐，两端一致）。
    fn read_u32(mem: &dyn VaMem, va: usize) -> u32 {
        let mut b = [0u8; 4];
        for (i, slot) in b.iter_mut().enumerate() {
            *slot = mem.read_u8(va + i);
        }
        u32::from_le_bytes(b)
    }

    /// 读 argv 块头（base + ARGV_OFF）的 argc；> ARGC_MAX 钳制（坏块防御，
    /// 不 panic）。`mem` = 内存注入（目标 = 直读绝对 VA；host 测试 =
    /// 假块切片）。
    pub fn argc_at_with(base: usize, mem: &dyn VaMem) -> usize {
        (read_u32(mem, base + ARGV_OFF) as usize).min(ARGC_MAX)
    }

    /// 第 i 个参数（0 起）。边界校验：i < argc、指针落在 argv 区内、
    /// 字符串在区内 NUL 终止、UTF-8 合法——违规 → `None`（不 panic）。
    /// `mem` = 内存注入（同上；解析语义与目标直读逐字节同构，含成功
    /// deref 路径）。
    pub fn arg_at_with<'a>(base: usize, i: usize, mem: &'a dyn VaMem) -> Option<&'a str> {
        let region = base + ARGV_OFF;
        let n = argc_at_with(base, mem);
        if i >= n {
            return None;
        }
        let header_end = region + 4 + 4 * n;
        let ptr = read_u32(mem, region + 4 + 4 * i) as usize;
        // 指针必须在字符串区内（≥ 头末端、< 区末端）——坏块/恶意指针拒绝。
        if ptr < header_end || ptr >= region + ARGV_MAX {
            return None;
        }
        // NUL 扫描（区内有界；未终止 → None）。
        let mut len = 0usize;
        loop {
            let b = mem.read_u8(ptr + len);
            if b == 0 {
                break;
            }
            len += 1;
            if ptr + len >= region + ARGV_MAX {
                return None;
            }
        }
        // UTF-8 校验（非法 → None）。
        core::str::from_utf8(mem.read_bytes(ptr, len)?).ok()
    }

    // ---- 目标直读包装（本进程 app 块；host 测试经 *_with 注入假块）----

    /// 读取给定 app 块的 argc。
    ///
    /// # Safety
    ///
    /// `base + ARGV_OFF..+ARGV_MAX` 必须无溢出地定位已映射、可读且已初始化
    /// 的 argv 块；该块在读取期间不能被并发修改。
    pub unsafe fn argc_at(base: usize) -> usize {
        argc_at_with(base, &RAW_VA_MEM)
    }

    /// 本进程 app 块的 argc。
    ///
    /// # Safety
    ///
    /// PM 必须已在 GO 前写完本进程的 argv 块，并在本次读取期间保持映射
    /// 可读、已初始化且不修改；同 [`argc_at`] 的地址条件适用。
    pub unsafe fn argc() -> usize {
        unsafe { argc_at(ARGV_BASE_VA) }
    }

    /// 读取给定 app 块的第 i 个参数。
    ///
    /// # Safety
    ///
    /// 除 [`argc_at`] 的条件外，argv 中被引用的字节必须位于同一 allocation，
    /// 在返回引用的整个有效期内保持映射、初始化且不可修改。数值地址或
    /// 1KiB 几何检查本身不能证明这些条件。
    pub unsafe fn arg_at(base: usize, i: usize) -> Option<&'static str> {
        arg_at_with(base, i, &RAW_VA_MEM)
    }

    /// 本进程 app 块的第 i 个参数。
    ///
    /// # Safety
    ///
    /// PM 在 GO 前完成 argv 发布，此后本进程仍持有只读的逻辑借用，且
    /// 其它 owner 不得在返回引用存续期间写入或解除该映射。地址和单一
    /// allocation 条件同 [`arg_at`]。
    pub unsafe fn arg(i: usize) -> Option<&'static str> {
        unsafe { arg_at(ARGV_BASE_VA, i) }
    }

    /// 收集本进程全部 argv 到 `argv`（容量 [`ARGC_MAX`]），返回 argc。
    /// `argc()` 已在 [`argc_at_with`] 处 `min(ARGC_MAX)` 上钳，无需二次
    /// 钳制；`arg(i)` 在 `i < argc` 时返回 None = pm argv 块构造违约
    /// （协议保证不发生）——按库内违约处理 panic（各 bin 的
    /// `app_panic_handler!` 可见），不静默降级为空参数。
    ///
    /// # Safety
    ///
    /// 同 [`arg`]：PM 必须已在 GO 前写完本进程 argv 块，并在返回引用
    /// 存续期间保持映射可读、已初始化且不可修改。
    pub unsafe fn collect_argv(argv: &mut [&'static str; ARGC_MAX]) -> usize {
        // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
        let n = unsafe { argc() };
        let mut i = 0usize;
        while i < n {
            // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
            argv[i] = match unsafe { arg(i) } {
                Some(s) => s,
                None => panic!("apps: argv block violation (arg within argc is None)"),
            };
            i += 1;
        }
        n
    }

    /// pm 退出协议（hello 同款，D43）：exit_request → 等 pm 批准（判别含
    /// sender == pm——防御性加固，编号空间与服务命令正交）→ 内核
    /// process_exit（pm 流程末步）。协议步骤行包 `if !quiet()` gate
    /// （Task N1：NORMAL 下 app 全程 = 输出 + 提示符，无服务噪音）。
    /// 仅 riscv64（含 ecall）。**RESULT-1**：等价 `exit_protocol_status(0)`。
    #[cfg(target_arch = "riscv64")]
    pub fn exit_protocol() -> ! {
        exit_protocol_status(0)
    }

    /// RESULT-1：exit_request 载荷 `[4..8]`=status u32 LE（0=成功）。
    /// 旧客户端不写该字段（Message::new 清零）= 0。
    #[cfg(target_arch = "riscv64")]
    pub fn exit_protocol_status(code: u32) -> ! {
        use shared::{Error, Message};
        use sos_services::console::{putdec, putstr};
        use sos_services::pm_protocol::PM_PID;
        use sos_services::protocol::CMD_EXIT_REQUEST;
        use sos_services::{quiet, syscall};

        if !quiet() {
            putstr("[sos-services] apps: exit requested via pm protocol (D43)\n");
        }
        let req = super::client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_EXIT_REQUEST;
        req.payload[4..8].copy_from_slice(&exit_status_bytes(code));
        let send_err = syscall::ipc_send(PM_PID, req);
        if !quiet() {
            putstr("[sos-services] apps: exit_request sent to service-pm (pid 1), err ");
            putdec(send_err as usize);
            putstr("\n");
        }
        loop {
            let msg = super::client::recv_msg_mut();
            let err = syscall::ipc_recv(msg);
            let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
            let echo = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
            if err == Error::Success && sender as usize == PM_PID && echo == CMD_EXIT_REQUEST {
                break;
            }
        }
        if !quiet() {
            putstr("[sos-services] apps: exit granted by service-pm — kernel exit (pm protocol final step)\n");
        }
        syscall::process_exit_with_status(code);
    }

    /// RESULT-1：status → 载荷 `[4..8]` 四字节（host 可测）。
    pub fn exit_status_bytes(code: u32) -> [u8; 4] {
        code.to_le_bytes()
    }

    /// RESULT-1：从 exit_request 风格 payload 读 status（不足 8 字节 → 0）。
    pub fn exit_status_from_payload(payload: &[u8]) -> u32 {
        if payload.len() < 8 {
            return 0;
        }
        u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]])
    }

    // ---- Task M2（D52）纯解析 helper（host 可测）----

    /// 十进制 pid 解析（纯数字；空/超 3 位/非数字 → None）。/bin/caps 的
    /// 可选 pid 参数用（默认目标 = shell pid 10）。
    pub fn parse_pid(s: &str) -> Option<usize> {
        if s.is_empty() || s.len() > 3 {
            return None;
        }
        let mut v = 0usize;
        for c in s.bytes() {
            if !(b'0'..=b'9').contains(&c) {
                return None;
            }
            v = v * 10 + (c - b'0') as usize;
        }
        Some(v)
    }

    /// 十进制秒解析（与 [`parse_pid`] 同规则：1–3 位纯数字）。/bin/sleep 用。
    pub fn parse_secs(s: &str) -> Option<usize> {
        parse_pid(s)
    }

    /// 解析 /bin/run 的目标。路径执行需在转发给 PM 的参数前写入完整路径。
    pub fn launch_target(name: &str) -> Option<(u32, Option<&str>)> {
        use sos_services::shell_protocol::{APP_CRASH, APP_HELLO, APP_NET, APP_PATH, APP_WASM};
        match name {
            "hello" => Some((APP_HELLO, None)),
            "crash" => Some((APP_CRASH, None)),
            "echo" => Some((APP_PATH, Some("/bin/echo"))),
            "wasm" => Some((APP_WASM, None)),
            "net" => Some((APP_NET, None)),
            path if path.starts_with('/') => Some((APP_PATH, Some(path))),
            _ => None,
        }
    }

    /// W2：解析 `lore init <mode>` 的模板初始化模式名。
    pub fn parse_lore_init_mode(mode: &str) -> Option<u32> {
        use sos_services::store_protocol::{
            INIT_MODE_FULL_COPY, INIT_MODE_SEED_COPY, INIT_MODE_SHARED_BASE,
        };
        match mode {
            "full-copy" => Some(INIT_MODE_FULL_COPY),
            "shared-base" => Some(INIT_MODE_SHARED_BASE),
            "seed-copy" => Some(INIT_MODE_SEED_COPY),
            _ => None,
        }
    }

    /// W3：解析 `lore handoff <src-branch>:<src-path>`。
    pub fn parse_handoff_src(spec: &str) -> Option<(&str, &str)> {
        let (branch, path) = spec.split_once(':')?;
        if branch.is_empty() || !path.starts_with('/') {
            return None;
        }
        Some((branch, path))
    }

    /// `/bin/top` 默认刷新间隔（毫秒）。
    pub const TOP_DEFAULT_INTERVAL_MS: u32 = 1_000;
    /// `/bin/top` 最小刷新间隔（毫秒）。
    pub const TOP_MIN_INTERVAL_MS: u32 = 100;
    /// `/bin/top` 最大刷新间隔（毫秒）。
    pub const TOP_MAX_INTERVAL_MS: u32 = 10_000;

    /// `/bin/top` 运行选项（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TopOpts {
        pub batch: bool,
        pub iterations: Option<usize>,
        pub interval_ms: u32,
    }

    impl TopOpts {
        pub const fn default_live() -> Self {
            Self {
                batch: false,
                iterations: None,
                interval_ms: TOP_DEFAULT_INTERVAL_MS,
            }
        }

        /// 实际渲染帧数上限：batch 模式省略 `-n` 时默认 1 帧，live 模式省略 `-n` 时持续刷新。
        pub const fn effective_iterations(self) -> Option<usize> {
            match self.iterations {
                Some(n) => Some(n),
                None if self.batch => Some(1),
                None => None,
            }
        }
    }

    /// `/bin/top` 命令行动作（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TopCmd {
        Help,
        Run(TopOpts),
    }

    /// `/bin/top` 命令行解析错误（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TopArgErr {
        UnknownArg,
        MissingValue,
        InvalidValue,
    }

    /// 正整数十进制解析（无溢出，拒绝空串、非数字与 0；供 `top -n/-d` 使用）。
    pub fn parse_pos_u32(s: &str) -> Option<u32> {
        if s.is_empty() {
            return None;
        }
        let mut v = 0u32;
        for c in s.bytes() {
            if !c.is_ascii_digit() {
                return None;
            }
            v = v.checked_mul(10)?.checked_add((c - b'0') as u32)?;
        }
        (v > 0).then_some(v)
    }

    /// 解析 `/bin/top [options]` 命令行参数（host 可测）：
    /// - 裸 `top`：进入 live 交互全屏模式（默认 `1000 ms`）；
    /// - `-b` / `--batch`：纯文本批处理快照（未传 `-n` 时默认 1 帧）；
    /// - `-n <count>`：渲染 `<count>` 帧后退出（`>= 1`）；
    /// - `-d <ms>`：刷新周期毫秒（钳制至 `100..=10000`）；
    /// - `-h` / `--help` / `help`：输出帮助菜单。
    pub fn parse_top_args(args: &[&str]) -> Result<TopCmd, TopArgErr> {
        let mut opts = TopOpts::default_live();
        let mut i = 0usize;
        while i < args.len() {
            match args[i] {
                "-h" | "--help" => return Ok(TopCmd::Help),
                "help" if i == 0 && args.len() == 1 => return Ok(TopCmd::Help),
                "-b" | "--batch" => {
                    opts.batch = true;
                    i += 1;
                }
                "-n" => {
                    let Some(val) = args.get(i + 1) else {
                        return Err(TopArgErr::MissingValue);
                    };
                    let n = parse_pos_u32(val).ok_or(TopArgErr::InvalidValue)?;
                    opts.iterations = Some(n as usize);
                    i += 2;
                }
                "-d" => {
                    let Some(val) = args.get(i + 1) else {
                        return Err(TopArgErr::MissingValue);
                    };
                    let ms = parse_pos_u32(val).ok_or(TopArgErr::InvalidValue)?;
                    opts.interval_ms = ms.clamp(TOP_MIN_INTERVAL_MS, TOP_MAX_INTERVAL_MS);
                    i += 2;
                }
                _ => return Err(TopArgErr::UnknownArg),
            }
        }
        Ok(TopCmd::Run(opts))
    }

    /// 将 10 MHz 单调时钟 ticks 格式化为 `HH:MM:SS`（小时回绕/饱和至两位数或按 99:59:59 内直出，host 可测）。
    pub fn format_uptime_hms(ticks: u64) -> [u8; 8] {
        let total_secs = ticks / 10_000_000;
        let hours = (total_secs / 3600).min(99) as u8;
        let mins = ((total_secs / 60) % 60) as u8;
        let secs = (total_secs % 60) as u8;
        [
            b'0' + (hours / 10),
            b'0' + (hours % 10),
            b':',
            b'0' + (mins / 10),
            b'0' + (mins % 10),
            b':',
            b'0' + (secs / 10),
            b'0' + (secs % 10),
        ]
    }

    /// `/bin/top` 进程面板排序方式（host 可测：`pid -> sys -> ipc -> pages`）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TopSort {
        Pid,
        Syscalls,
        Ipc,
        Pages,
    }

    impl TopSort {
        pub const fn next(self) -> Self {
            match self {
                Self::Pid => Self::Syscalls,
                Self::Syscalls => Self::Ipc,
                Self::Ipc => Self::Pages,
                Self::Pages => Self::Pid,
            }
        }

        pub const fn label(self) -> &'static str {
            match self {
                Self::Pid => "pid",
                Self::Syscalls => "sys",
                Self::Ipc => "ipc",
                Self::Pages => "pages",
            }
        }

        pub const fn panel_title(self) -> &'static [u8] {
            match self {
                Self::Pid => b"Processes [sort: pid]",
                Self::Syscalls => b"Processes [sort: sys]",
                Self::Ipc => b"Processes [sort: ipc]",
                Self::Pages => b"Processes [sort: pages]",
            }
        }
    }

    /// `/bin/top` 进程排序键（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TopProcKey {
        pub pid: usize,
        pub syscalls: u32,
        pub ipc_total: u64,
        pub mapped_pages: u16,
    }

    /// 按 `sort` 生成进程展示下标序列（PID 升序 / SYS 降序 / IPC 降序 / PAGES 降序，同值按 PID 升序）。
    pub fn sort_top_procs(keys: &[TopProcKey], sort: TopSort, order: &mut [usize]) -> usize {
        let n = keys.len().min(order.len());
        for (i, slot) in order[..n].iter_mut().enumerate() {
            *slot = i;
        }
        for i in 1..n {
            let mut j = i;
            while j > 0 {
                let a = keys[order[j - 1]];
                let b = keys[order[j]];
                let in_order = match sort {
                    TopSort::Pid => a.pid <= b.pid,
                    TopSort::Syscalls => {
                        a.syscalls > b.syscalls || (a.syscalls == b.syscalls && a.pid <= b.pid)
                    }
                    TopSort::Ipc => {
                        a.ipc_total > b.ipc_total || (a.ipc_total == b.ipc_total && a.pid <= b.pid)
                    }
                    TopSort::Pages => {
                        a.mapped_pages > b.mapped_pages
                            || (a.mapped_pages == b.mapped_pages && a.pid <= b.pid)
                    }
                };
                if in_order {
                    break;
                }
                order.swap(j - 1, j);
                j -= 1;
            }
        }
        n
    }

    /// `/bin/top` 交互快捷键动作（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TopKey {
        Quit,
        Refresh,
        CycleSort,
        SelectNext,
        SelectPrev,
        ToggleFreeze,
        ToggleHelp,
    }

    /// 解码 `/bin/top` 输入字节（支持 `q`/`r`/`s`/`j`/`k`/`f`/`h`/`?`、ANSI/SS3 上下方向键，并完整吞入复合 CSI 序列）。
    pub fn decode_top_key(esc: &mut crate::line_edit::Esc, b: u8) -> Option<TopKey> {
        use crate::line_edit::Esc;
        if !matches!(*esc, Esc::Idle) {
            if b == 0x03 {
                *esc = Esc::Idle;
                return Some(TopKey::Quit);
            }
            if b == 0x1b {
                *esc = Esc::Esc;
                return None;
            }
        }
        match (*esc, b) {
            (Esc::Idle, b'q' | b'Q' | 0x03) => Some(TopKey::Quit),
            (Esc::Idle, b'r' | b'R') => Some(TopKey::Refresh),
            (Esc::Idle, b's' | b'S') => Some(TopKey::CycleSort),
            (Esc::Idle, b'j' | b'J') => Some(TopKey::SelectNext),
            (Esc::Idle, b'k' | b'K') => Some(TopKey::SelectPrev),
            (Esc::Idle, b'f' | b'F') => Some(TopKey::ToggleFreeze),
            (Esc::Idle, b'h' | b'H' | b'?') => Some(TopKey::ToggleHelp),
            (Esc::Idle, 0x1b) => {
                *esc = Esc::Esc;
                None
            }
            (Esc::Idle, _) => None,
            (Esc::Esc, b'[') => {
                *esc = Esc::Csi;
                None
            }
            (Esc::Esc, b'O') => {
                *esc = Esc::Ss3;
                None
            }
            (Esc::Esc, _) => {
                *esc = Esc::Idle;
                None
            }
            (Esc::Ss3, b'A') => {
                *esc = Esc::Idle;
                Some(TopKey::SelectPrev)
            }
            (Esc::Ss3, b'B') => {
                *esc = Esc::Idle;
                Some(TopKey::SelectNext)
            }
            (Esc::Ss3, _) => {
                *esc = Esc::Idle;
                None
            }
            (Esc::Csi, b'A') => {
                *esc = Esc::Idle;
                Some(TopKey::SelectPrev)
            }
            (Esc::Csi, b'B') => {
                *esc = Esc::Idle;
                Some(TopKey::SelectNext)
            }
            (Esc::Csi, b'0'..=b'9') => {
                *esc = Esc::CsiParam((b - b'0') as u16);
                None
            }
            (Esc::Csi, 0x20..=0x3f) => {
                *esc = Esc::CsiIgnore;
                None
            }
            (Esc::Csi, _) => {
                *esc = Esc::Idle;
                None
            }
            (Esc::CsiParam(n), b'0'..=b'9') => {
                *esc = Esc::CsiParam(
                    n.saturating_mul(10)
                        .saturating_add((b - b'0') as u16)
                        .min(9999),
                );
                None
            }
            (Esc::CsiParam(_), 0x20..=0x3f) => {
                *esc = Esc::CsiIgnore;
                None
            }
            (Esc::CsiParam(_), _) => {
                *esc = Esc::Idle;
                None
            }
            (Esc::CsiIgnore, 0x20..=0x3f) => None,
            (Esc::CsiIgnore, _) => {
                *esc = Esc::Idle;
                None
            }
        }
    }

    /// 按方向增量钳制 Workspaces 面板选中行下标（host 可测）。
    pub fn move_ws_selection(selected: usize, count: usize, delta: isize) -> usize {
        if count == 0 {
            return 0;
        }
        let max_idx = count - 1;
        if delta > 0 {
            selected.saturating_add(1).min(max_idx)
        } else if delta < 0 {
            selected.min(max_idx).saturating_sub(1)
        } else {
            selected.min(max_idx)
        }
    }

    /// D2：解析 `lore sync mark <path> <sync|local-only>` 的同步分类名（`true` 表示 `local-only`）。
    pub fn parse_sync_class(class: &str) -> Option<bool> {
        match class {
            "sync" => Some(false),
            "local-only" => Some(true),
            _ => None,
        }
    }

    /// F5：解析 `caps supervise-fault <svc>` 受监督系统服务标识，返回 `(pid, canonical_name)`（host 可测）。
    pub fn parse_supervised_service(name: &str) -> Option<(usize, &'static str)> {
        match name {
            "reg" | "ipc-reg" | "service-ipc-reg" => Some((3, "service-ipc-reg")),
            "store" | "service-store" => Some((4, "service-store")),
            "blk" | "service-blk" => Some((5, "service-blk")),
            "vfs" | "service-vfs" => Some((6, "service-vfs")),
            "asm" | "assembler" | "service-assembler" => Some((7, "service-assembler")),
            "net" | "service-net" => Some((8, "service-net")),
            _ => None,
        }
    }

    /// L2/UDP 跨 QEMU Lore 增量 CAS 同步以太网协议常量与帧编解码器（`ETHERTYPE_LORE_SYNC = 0x88B6`，host 可测）。
    pub const NET_SYNC_ETHERTYPE: u16 = 0x88B6;
    pub const NET_SYNC_MAGIC: [u8; 4] = *b"LSNC";
    pub const NET_SYNC_PKT_HELLO: u8 = 1;
    pub const NET_SYNC_PKT_DATA: u8 = 2;
    pub const NET_SYNC_PKT_ACK: u8 = 3;
    pub const NET_SYNC_ROLE_SERVER: u8 = 1;
    pub const NET_SYNC_ROLE_CLIENT: u8 = 2;
    pub const NET_SYNC_HDR_LEN: usize = 26;
    pub const NET_SYNC_FRAME_LEN: usize = 64;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct NetSyncPacket {
        pub pkt_kind: u8,
        pub sender_role: u8,
        pub chan_msg_kind: u8,
        pub subframe_len: u8,
        pub seq: u16,
        pub session_id: u16,
        pub subframe: [u8; 32],
    }

    /// 将单个 `chan_frame`（或握手/确认包）封装为 64B 标准最小 L2 以太网广播帧。
    pub fn encode_net_sync_frame(
        pkt_kind: u8,
        sender_role: u8,
        chan_msg_kind: u8,
        seq: u16,
        session_id: u16,
        subframe: &[u8],
        out: &mut [u8; NET_SYNC_FRAME_LEN],
    ) -> Option<usize> {
        if !matches!(pkt_kind, NET_SYNC_PKT_HELLO | NET_SYNC_PKT_DATA | NET_SYNC_PKT_ACK)
            || !matches!(sender_role, NET_SYNC_ROLE_SERVER | NET_SYNC_ROLE_CLIENT)
            || session_id == 0
        {
            return None;
        }
        if pkt_kind == NET_SYNC_PKT_DATA {
            if subframe.is_empty() || subframe.len() > 32 {
                return None;
            }
        } else if !subframe.is_empty() {
            return None;
        }
        out.fill(0);
        out[0..6].fill(0xFF);
        out[6..12].copy_from_slice(&[0x02, b'S', b'O', b'S', sender_role, 0x01]);
        out[12..14].copy_from_slice(&NET_SYNC_ETHERTYPE.to_be_bytes());
        out[14..18].copy_from_slice(&NET_SYNC_MAGIC);
        out[18] = pkt_kind;
        out[19] = sender_role;
        out[20] = chan_msg_kind;
        out[21] = subframe.len() as u8;
        out[22..24].copy_from_slice(&seq.to_le_bytes());
        out[24..26].copy_from_slice(&session_id.to_le_bytes());
        if !subframe.is_empty() {
            out[NET_SYNC_HDR_LEN..NET_SYNC_HDR_LEN + subframe.len()].copy_from_slice(subframe);
        }
        Some(NET_SYNC_FRAME_LEN)
    }

    /// 解码收到的 L2 以太网帧；非 `0x88B6`/`LSNC` 或几何越界返回 `None`。
    pub fn decode_net_sync_frame(raw: &[u8]) -> Option<NetSyncPacket> {
        if raw.len() < NET_SYNC_HDR_LEN {
            return None;
        }
        if raw[12..14] != NET_SYNC_ETHERTYPE.to_be_bytes() || raw[14..18] != NET_SYNC_MAGIC {
            return None;
        }
        let pkt_kind = raw[18];
        let sender_role = raw[19];
        let chan_msg_kind = raw[20];
        let subframe_len = raw[21] as usize;
        let seq = u16::from_le_bytes([raw[22], raw[23]]);
        let session_id = u16::from_le_bytes([raw[24], raw[25]]);
        if !matches!(pkt_kind, NET_SYNC_PKT_HELLO | NET_SYNC_PKT_DATA | NET_SYNC_PKT_ACK)
            || !matches!(sender_role, NET_SYNC_ROLE_SERVER | NET_SYNC_ROLE_CLIENT)
            || session_id == 0
            || subframe_len > 32
            || NET_SYNC_HDR_LEN + subframe_len > raw.len()
        {
            return None;
        }
        if pkt_kind == NET_SYNC_PKT_DATA && subframe_len == 0 {
            return None;
        }
        if pkt_kind != NET_SYNC_PKT_DATA && subframe_len != 0 {
            return None;
        }
        let mut subframe = [0u8; 32];
        subframe[..subframe_len]
            .copy_from_slice(&raw[NET_SYNC_HDR_LEN..NET_SYNC_HDR_LEN + subframe_len]);
        Some(NetSyncPacket {
            pkt_kind,
            sender_role,
            chan_msg_kind,
            subframe_len: subframe_len as u8,
            seq,
            session_id,
            subframe,
        })
    }

    /// 判断参数是否为统一帮助标志（`help` / `-h` / `--help`，供多子命令工具使用）。
    pub fn is_help_flag(s: &str) -> bool {
        matches!(s, "help" | "-h" | "--help")
    }

    /// 判断参数是否为标准帮助选项（`-h` / `--help`，供文件/文本单命令工具使用，避免误伤名为 `help` 的文件）。
    pub fn is_help_opt(s: &str) -> bool {
        matches!(s, "-h" | "--help")
    }

    /// 字节切片版帮助选项判定（`-h` / `--help`）。
    pub fn is_help_opt_bytes(arg: &[u8]) -> bool {
        arg == b"-h" || arg == b"--help"
    }

    /// 校验 Workspace 自定义 ASCII 名称（1..=16 字节 `[a-zA-Z0-9_-]`，禁止纯数字串，host 可测）。
    pub fn validate_ws_name(name: &str) -> bool {
        let b = name.as_bytes();
        if b.is_empty() || b.len() > 16 {
            return false;
        }
        if !b
            .iter()
            .all(|&c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return false;
        }
        if b.iter().all(|c| c.is_ascii_digit()) {
            return false;
        }
        true
    }

    /// 解析 `ws create [--compute] [name]` 的创建模式与可选名称（host 可测）。
    pub fn parse_ws_create_args<'a>(
        arg1: Option<&'a str>,
        arg2: Option<&'a str>,
        arg3: Option<&'a str>,
    ) -> Option<(usize, Option<&'a str>)> {
        if arg3.is_some() {
            return None;
        }
        match (arg1, arg2) {
            (None, None) => Some((shared::WS_CREATE_INTERACTIVE, None)),
            (Some("--compute"), None) => Some((shared::WS_CREATE_COMPUTE, None)),
            (Some("--compute"), Some(name))
                if !name.starts_with('-') && validate_ws_name(name) =>
            {
                Some((shared::WS_CREATE_COMPUTE, Some(name)))
            }
            (Some(name), None) if !name.starts_with('-') && validate_ws_name(name) => {
                Some((shared::WS_CREATE_INTERACTIVE, Some(name)))
            }
            _ => None,
        }
    }

    /// 解析 `ws create [--compute]` 的创建模式参数（host 可测）。
    pub fn parse_ws_create_mode(arg: Option<&str>) -> Option<usize> {
        match arg {
            None => Some(shared::WS_CREATE_INTERACTIVE),
            Some("--compute") => Some(shared::WS_CREATE_COMPUTE),
            _ => None,
        }
    }

    /// 解析 `ws attention <id|name> <high|normal|low|1..10000>` 权重参数（host 可测）。
    pub fn parse_ws_attention(s: &str) -> Option<usize> {
        match s {
            "high" => Some(400),
            "normal" => Some(100),
            "low" => Some(50),
            _ => {
                if s.is_empty() || s.len() > 5 {
                    return None;
                }
                let mut acc = 0usize;
                for b in s.bytes() {
                    if !b.is_ascii_digit() {
                        return None;
                    }
                    acc = acc.checked_mul(10)?.checked_add((b - b'0') as usize)?;
                }
                (1..=10_000).contains(&acc).then_some(acc)
            }
        }
    }

    /// ws 子命令 → syscall 12 op 码（shared WS_OP_*；/bin/ws 用，host 可测）。
    /// 未知子命令 → None（结构化 usage，不猜测）。
    pub fn ws_sub_op(sub: &str) -> Option<u32> {
        match sub {
            "list" => Some(shared::WS_OP_LIST),
            "status" => Some(shared::WS_OP_STATUS),
            "create" => Some(shared::WS_OP_CREATE),
            "destroy" => Some(shared::WS_OP_DESTROY),
            "restart" => Some(shared::WS_OP_RESTART),
            "switch" => Some(shared::WS_OP_SWITCH),
            "rename" => Some(shared::WS_OP_SET_NAME),
            "attention" => Some(shared::WS_OP_SET_WEIGHT),
            "grow" => Some(shared::WS_OP_GROW),
            "quota" => Some(shared::WS_OP_QUOTA),
            "shrink" => Some(shared::WS_OP_SHRINK),
            "freeze" => Some(shared::WS_OP_FREEZE),
            "thaw" => Some(shared::WS_OP_THAW),
            "daemon" => Some(shared::WS_OP_DAEMON),
            "logs" => Some(shared::WS_OP_VCON_DUMP),
            "irqs" => Some(shared::WS_OP_SCHED_INFO),
            _ => None,
        }
    }

    /// ws guest 状态码 → 显示名（shared WS_STATE_*；未知值如实显示码，
    /// 不吞没）。
    pub fn ws_state_name(state: u32) -> Option<&'static str> {
        match state {
            shared::WS_STATE_RUNNING => Some("Running"),
            shared::WS_STATE_DEAD => Some("Dead"),
            shared::WS_STATE_DONE => Some("Done"),
            shared::WS_STATE_FROZEN => Some("Frozen"),
            _ => None,
        }
    }

    // ---- Task Shell-app（D54）纯逻辑：tokenize / dispatch / resolve_path ----

    /// vfs 路径上限（与 service_shell PATH_MAX / vfs split_path 同值 128）。
    pub const SHELL_PATH_MAX: usize = 128;

    /// REPL 分发分类（v1 内建 = cd/exit/help/about/feat/history/jobs/fg；其余 PATH exec）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ShellCmd {
        Empty,
        Cd,
        Exit,
        Help,
        About,
        Feat,
        Export,
        Unset,
        Printenv,
        Call,
        Alias,
        Unalias,
        Pkg,
        Mount,
        Umount,
        Poweroff,
        History,
        Jobs,
        Fg,
        Path,
    }

    /// Builtin names and their dispatch classes share one source so the shell
    /// completer cannot drift from command dispatch.
    pub const BUILTINS: &[(&[u8], ShellCmd)] = &[
        (b"cd", ShellCmd::Cd),
        (b"exit", ShellCmd::Exit),
        (b"help", ShellCmd::Help),
        (b"about", ShellCmd::About),
        (b"feat", ShellCmd::Feat),
        (b"export", ShellCmd::Export),
        (b"unset", ShellCmd::Unset),
        (b"printenv", ShellCmd::Printenv),
        (b"call", ShellCmd::Call),
        (b"alias", ShellCmd::Alias),
        (b"unalias", ShellCmd::Unalias),
        (b"pkg", ShellCmd::Pkg),
        (b"mount", ShellCmd::Mount),
        (b"umount", ShellCmd::Umount),
        (b"poweroff", ShellCmd::Poweroff),
        (b"history", ShellCmd::History),
        (b"jobs", ShellCmd::Jobs),
        (b"fg", ShellCmd::Fg),
    ];

    /// `/bin/kill` 目标类型（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum KillTarget {
        Pid(usize),
        Job(u32),
    }

    /// `/bin/kill` 命令行解析结果（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum KillCmd {
        Help,
        Kill(KillTarget),
    }

    /// 解析 `/bin/kill <pid|%job>`（支持 `-h`/`--help`；拒绝空参数、多参数、`%0`、非数字，host 可测）。
    pub fn parse_kill_args(args: &[&str]) -> Result<KillCmd, ()> {
        match args {
            ["-h"] | ["--help"] => Ok(KillCmd::Help),
            [spec] => {
                if let Some(rest) = spec.strip_prefix('%') {
                    let id = parse_pos_u32(rest).ok_or(())?;
                    Ok(KillCmd::Kill(KillTarget::Job(id)))
                } else {
                    let pid = parse_pid(spec).ok_or(())?;
                    Ok(KillCmd::Kill(KillTarget::Pid(pid)))
                }
            }
            _ => Err(()),
        }
    }

    /// Shell `fg [job_id|%job_id]` 解析结果（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum FgCmd {
        Help,
        Latest,
        Job(u32),
    }

    /// 解析 `fg [job | %job]` 参数（host 可测）。
    pub fn parse_fg_arg(arg: &[u8]) -> Result<FgCmd, ()> {
        let (first, rest) = split_cmd(arg);
        if first.is_empty() {
            return Ok(FgCmd::Latest);
        }
        if !rest.is_empty() {
            return Err(());
        }
        if is_help_opt_bytes(first) {
            return Ok(FgCmd::Help);
        }
        let s = core::str::from_utf8(first).map_err(|_| ())?;
        let num = s.strip_prefix('%').unwrap_or(s);
        let id = parse_pos_u32(num).ok_or(())?;
        Ok(FgCmd::Job(id))
    }

    /// 解析 `jobs [-h|--help]` 参数（返回 `Ok(true)` 表示帮助，`Ok(false)` 表示列举，host 可测）。
    pub fn parse_jobs_arg(arg: &[u8]) -> Result<bool, ()> {
        let (first, rest) = split_cmd(arg);
        if first.is_empty() {
            return Ok(false);
        }
        if rest.is_empty() && is_help_opt_bytes(first) {
            return Ok(true);
        }
        Err(())
    }

    /// 引号感知剥离行尾后台执行运算符 `&`（host 可测）：
    /// - 引号内的 `&` 按字面保留，返回 `Some((trimmed, false))`；
    /// - 合法尾部单 `&` 返回 `Some((cmd_without_amp, true))`；
    /// - 孤立 `&` 或尾部 `&&` 返回 `None`（语法错误）。
    pub fn split_background(line: &[u8]) -> Option<(&[u8], bool)> {
        let trimmed = line.trim_ascii();
        if trimmed.is_empty() {
            return Some((trimmed, false));
        }
        let mut quote: Option<u8> = None;
        let last_idx = trimmed.len() - 1;
        for (i, &b) in trimmed.iter().enumerate() {
            if i == last_idx && quote.is_none() && b == b'&' {
                if last_idx > 0 && trimmed[last_idx - 1] == b'&' {
                    return None;
                }
                let inner = trimmed[..last_idx].trim_ascii();
                if inner.is_empty() || inner.ends_with(b"&") {
                    return None;
                }
                return Some((inner, true));
            }
            match quote {
                None if b == b'"' || b == b'\'' => quote = Some(b),
                Some(q) if b == q => quote = None,
                _ => {}
            }
        }
        if quote.is_some() {
            return None;
        }
        Some((trimmed, false))
    }

    /// 按空格依次返回全部非空词。
    pub fn tokenize(line: &[u8]) -> impl Iterator<Item = &[u8]> {
        line.split(|&b| b == b' ').filter(|word| !word.is_empty())
    }

    /// 拆首 token = 命令、去前导空格后余段 = 参数（echo/write 余段保空格）。
    #[inline(never)]
    pub fn split_cmd(line: &[u8]) -> (&[u8], &[u8]) {
        let mut i = 0usize;
        while i < line.len() && line[i] == b' ' {
            i += 1;
        }
        let start = i;
        while i < line.len() && line[i] != b' ' {
            i += 1;
        }
        let cmd = &line[start..i];
        while i < line.len() && line[i] == b' ' {
            i += 1;
        }
        (cmd, &line[i..])
    }

    /// 内建 vs PATH 分类（v1 不含 demo；未知名 → Path，由 PATH STAT 裁决）。
    #[inline(never)]
    pub fn classify(cmd: &[u8]) -> ShellCmd {
        if cmd.is_empty() {
            return ShellCmd::Empty;
        }
        for &(name, class) in BUILTINS {
            if cmd == name {
                return class;
            }
        }
        ShellCmd::Path
    }

    const PATH_SEG_MAX: usize = 32;

    /// 将路径切片按 `/` 切分并压入归一化分量栈（跳过空段与 `.`，遇 `..` 弹出并钳制于根）。
    /// 返回 `false` 表示分量数超过 `segs` 容量。
    fn push_path_segments<'a>(
        part: &'a [u8],
        segs: &mut [&'a [u8]; PATH_SEG_MAX],
        depth: &mut usize,
    ) -> bool {
        for seg in part.split(|&b| b == b'/') {
            if seg.is_empty() || seg == b"." {
                continue;
            }
            if seg == b".." {
                if *depth > 0 {
                    *depth -= 1;
                }
                continue;
            }
            if *depth >= segs.len() {
                return false;
            }
            segs[*depth] = seg;
            *depth += 1;
        }
        true
    }

    /// 按 cwd 解析并规范化路径（POSIX / FS-1）：
    /// - 空 arg → cwd 原样（无参 `ls` = 列当前目录，不加尾 `/`）；
    /// - 去除多余/尾部 `/` 与 `.`，将 `..` 向上回退并钳制于根 `/`；
    /// - 相对路径在非空 `cwd` 下先拼接 `cwd` 再规范化，空 `cwd` 下保留相对形态；
    /// - 输出钳制到 `out.len().min(SHELL_PATH_MAX)`。
    #[inline(never)]
    pub fn resolve_path(cwd: &[u8], arg: &[u8], out: &mut [u8]) -> usize {
        let cap = out.len().min(SHELL_PATH_MAX);
        if cap == 0 {
            return 0;
        }
        if arg.is_empty() {
            let n = cwd.len().min(cap);
            if n > 0 {
                out[..n].copy_from_slice(&cwd[..n]);
            }
            return n;
        }
        let arg_abs = arg.starts_with(b"/");
        let absolute = arg_abs || cwd.starts_with(b"/");
        let mut segs: [&[u8]; PATH_SEG_MAX] = [&[]; PATH_SEG_MAX];
        let mut depth = 0usize;
        if !arg_abs && !cwd.is_empty() {
            let _ = push_path_segments(cwd, &mut segs, &mut depth);
        }
        let _ = push_path_segments(arg, &mut segs, &mut depth);
        if depth == 0 {
            if absolute {
                out[0] = b'/';
                return 1;
            }
            return 0;
        }
        let mut n = 0usize;
        for (idx, seg) in segs[..depth].iter().enumerate() {
            if absolute || idx > 0 {
                if n >= cap {
                    break;
                }
                out[n] = b'/';
                n += 1;
            }
            let take = seg.len().min(cap - n);
            out[n..n + take].copy_from_slice(&seg[..take]);
            n += take;
        }
        n
    }

    /// 路径类命令（exec 前按 cwd 把首参解析为绝对路径）。
    /// M6：touch/cp/mv/find 加入；cp/mv 解析两个路径；find 仅首参。
    pub fn is_path_cmd(cmd: &[u8]) -> bool {
        matches!(
            cmd,
            b"ls"
                | b"cat"
                | b"more"
                | b"edit"
                | b"wc"
                | b"head"
                | b"tail"
                | b"mkdir"
                | b"rm"
                | b"write"
                | b"touch"
                | b"cp"
                | b"mv"
                | b"find"
                | b"sort"
                | b"uniq"
        )
    }

    // ---- NORMAL 默认 shell 用户可见文案（apps-shell 打印；VERIFY 服务
    // shell 仍用 demo_protocol::BANNER，字节稳定）----

    /// 干净 OS 启动欢迎横幅第一行（第二行按 ws ID 动态输出）。
    pub const NORMAL_BANNER: &str = "ScriptOS v0.2 (riscv64, HiveBase, 512 MiB)\n";

    /// Shell `help` 80 列对齐分组速查表（每行严格 <= 78 列）。
    pub const HELP_LINES: &[&str] = &["\
ScriptOS Shell - Command Reference

Workspaces & Monitor:
  ws <subcmd>         Manage interactive workspaces & compute workers
  top [-b|-n|-d]      Live 80x24 workspace & process telemetry monitor
  ps [ipc|stats]      List processes, 1:1 threads, IPC schemas & telemetry
  stress [opts]       Run SMP CPU, elastic-stack, Futex & VFS workloads
  kill <pid|%job>     Terminate a user process or background job
  poweroff / shutdown Drain all workspaces, flush disks & power off ScriptOS
  fastfetch [-a|-l]   Display ScriptOS ASCII logo & live hardware/OS summary
  lsdev [-v]          Inspect FDT hardware topology, user drivers & PLIC IRQs
  dmesg [-c]          Print or clear boot, kernel & service log
  df / free / uptime  Show space table, MM memory pools, or system uptime
  uname [-a|-s|-r|-m] Print OS name, version, architecture, or full info
  which <cmd...>      Locate builtins, /bin PIEs, or active /pkg packages
  env [subcmd]        Inspect or commit 3-tier versioned workspace env
  shell [-c|file]     Spawn nested interactive subshell or run command/script

Networking (service-net):
  ifconfig [subcmd]   Inspect or configure eth0, channel, IPv4/GW/DNS & ARP
  ping [opts] <host>  Send ICMPv4 echo probes with DNS & RTT telemetry
  dns <host|subcmd>   Resolve IPv4 hostnames or manage DNS cache & server
  curl [opts] <url>   Fetch HTTP/1.x URLs to stdout/pipes or VFS files
  netstat [-a|-i]     Show channel throughput or full NIC & protocol stats

Packages & Security:
  pkg <subcmd>        List, apply, export, install, or uninstall packages
  caps [subcmd]       Query capabilities, /safe leases, templates & policy
  run <target>        Run built-in package, PIE ELF, or .wasm module

Storage & Sync (Lore):
  lore <subcmd>       Branches, commit/discard, trash, sync & OCI ingest
  snapshot <name>     Create a CoW snapshot branch of /
  rollback <branch>   Switch / back to an existing Lore branch

Files & Text:
  ls [-l|-1] [path]   List directory entries (multi-column, colored)
  du [opts] [path...] Parallel disk space usage summary (-s/-h/-a/-j)
  lz4 [opts] <s> [d]  Parallel block LZ4 compressor & verifier (-d/-t/-j)
  cat / more          Display files or interactively page through text
  edit <path>         Full-screen 80x24 text editor (Ctrl-S/Ctrl-Q)
  head / tail         Display first or last lines or bytes of a file
  write / touch       Create files or write inline text
  mkdir / rm [-r]     Create or remove files and directories
  cp / mv / dd        Copy, move, or raw-copy files
  find / cmp          Search directories or compare two files
  wc / grep / sort    Count, parallel grep (-rni), or merge sort (-nru)
  blake3sum [opts]    Parallel BLAKE3 file/tree digest & check (-r/-c/-j)
  test <expr>         Evaluate file (-f/-d) or string (-z/-n/=/!=) tests
  echo / pwd / clear  Print text, working directory, or clear screen
  sleep <secs>        Sleep for N seconds

Shell Builtins:
  cd [path | -]       Change dir (bare -> /data; '-' -> previous dir)
  mount / umount      Manage dynamic /mnt ramfs, bind & /mnt/disk mounts
  jobs / fg [job]     List background jobs or bring a job to foreground
  export / unset      Manage session overlay env (printenv / env commit)
  alias / unalias     List, define, or remove service aliases (with call)
  history [-w|-c]     Show, save (/mnt/disk/.history), or clear history
  feat / about        Show ScriptOS capabilities and system overview
  help / exit [code]  Show this reference or exit current shell session

Shell Syntax & Hotkeys:
  a | b | c | d       Concurrent 4-stage streaming pipes; < in, > / >> out
  cmd &               Launch command in background (weight 50; jobs / fg)
  a ; b / && / ||     Sequential (;) or conditional chaining; $VAR, $?
  Ctrl-] 0..7 / l     Global quick-switch to ws 0..7 or list workspaces
  Diagnostics:        blktest (RAM disk shared-block data plane self-test)

Tip: run '<command> --help' for subcommands and examples.
"];

    /// `/bin/ws` 80 列分组帮助菜单。
    pub const WS_HELP: &str = "\
ws - Manage ScriptOS workspaces

Usage: ws <subcommand> [args...]

Workspaces:
  list                     List workspaces (weight, hart, mig, mem, slices)
  create [--compute] [nm]  Create interactive workspace (32 MiB, SMP)
                           Use --compute for a 2 MiB parallel compute worker
  rename <id|name> <new>   Rename workspace (1..16 chars [a-zA-Z0-9_-])
  switch <id|name>         Switch foreground shell to workspace
  status <id|name>         Show state, region, weight, hart & migration stats
  logs <id|name> [--clear] Inspect (or clear) buffered virtual console log
  blueprint [op] [opts]    Manage next-boot blueprint (status|stage|clear)
  restart <id|name>        Destroy and recreate workspace (promotes blueprint)
  destroy <id|name>        Terminate background workspace & reclaim RAM

Scheduling & Memory:
  attention <id|name> <w>  Set weight (high=400|normal=100|low=50|1..10000)
  freeze <id|name>         Freeze background workspace (0% CPU)
  thaw <id|name>           Resume a frozen workspace
  daemon <id|name> on|off  Keep workspace running when backgrounded
  quota <id|name>          Show memory allocation of workspace
  grow <id|name> <blocks>  Grow workspace RAM by N x 2 MiB blocks
  shrink <id|name> <n>     Shrink workspace RAM by N x 2 MiB blocks
  irqs                     Show PLIC UART0 RX hardware interrupt count

Cross-Workspace IPC:
  send <id|name> <msg...>  Send up to 32-byte frame to workspace
  recv                     Receive next frame from this workspace mailbox
  chan [id|name]           Show channel throughput, latency & slices

Hotkeys:
  Ctrl-] 0..7              Instant global quick-switch to workspace 0..7
  Ctrl-] l                 Print compact live workspace summary
  Ctrl-] Ctrl-]            Send literal Ctrl-] (0x1D) to foreground app

Examples:
  ws create dev            Create named interactive workspace 'dev'
  ws switch dev            Enter workspace 'dev' ([dev] / >)
  ws rename dev lab        Rename 'dev' to 'lab' ([lab] / >)
  ws attention 1 high      Boost workspace 1 attention weight to 400
  ws create --compute      Spawn a symmetric SMP parallel compute worker
";

    /// `/bin/more` 80 列帮助菜单。
    pub const MORE_HELP: &str = "\
more - Interactive terminal pager (transparent pass-through when piped)

Usage: more [path]

Interactive Keys:
  Space                    Advance one page (23 lines)
  Enter                    Advance one line
  b                        Scroll back one page
  q / Ctrl-C               Quit pager

Examples:
  more /mnt/disk/README.TXT Page through a file interactively
  ls /bin | more | wc -l   Transparently pass through in a pipeline
";

    /// `/bin/edit` 80 列帮助菜单。
    pub const EDIT_HELP: &str = "\
edit - Lightweight 80x24 full-screen text editor

Usage: edit <path>

Keys:
  Ctrl-S                   Save buffer to <path>
  Ctrl-Q                   Quit (warns once if buffer has unsaved edits)
  Ctrl-L                   Force full-screen redraw
  Arrows / Home / End      Move cursor within text
  PgUp / PgDn              Scroll viewport by one page (22 lines)
  Enter / Backspace / Del  Insert newline or delete characters

Examples:
  edit /tmp/notes.txt      Edit or create a new file
  edit /data/config.txt    Edit a persistent file under /data
";

    /// `/bin/dmesg` 80 列分组帮助菜单。
    pub const DMESG_HELP: &str = "\
dmesg - Print or clear the workspace boot and kernel log

Usage: dmesg [options]

Options:
  (none)                   Print buffered boot, kernel & service messages
  -c | --clear             Print buffered messages and clear the ring buffer
  -h | --help              Show this help message

Examples:
  dmesg                    Inspect HiveBase, kernel & service startup log
  dmesg -c                 Dump and clear the workspace log buffer
";

    /// `/bin/df` 80 列帮助菜单。
    pub const DF_HELP: &str = "\
df - Report ScriptOS mounted spaces, types and live status

Usage: df [-h|--help]

Examples:
  df                       Show all 8 ScriptOS filesystem spaces
  df | grep /pkg           Filter active package mount summary
";

    /// `/bin/which` 80 列帮助菜单。
    pub const WHICH_HELP: &str = "\
which - Locate shell builtins, /bin system PIEs, or active /pkg packages

Usage: which <command...>

Examples:
  which cd ls sum          Resolve builtin, system PIE & official package
  which community/sum      Resolve qualified third-party package
";

    /// `/bin/free` 80 列帮助菜单。
    pub const FREE_HELP: &str = "\
free - Display service-mm 2MiB/4KiB memory pools and workspace quota

Usage: free [-c|--commit|-t|--tier|-d|--drop-caches] [-h|--help]

Options:
  -c | --commit            Include commitment ledger & discardable tier
  -t | --tier              Include E2 discardable cache tier telemetry
  -d | --drop-caches       Drop discardable cache pages (top-level only)
  -h | --help              Show this help message

Examples:
  free                     Show live block pool, 4KiB slab & ws quota
  free -c                  Include commitment ledger & discardable tier
  free --drop-caches       Flush clean discardable cache pages in MM
";

    /// `/bin/uptime` 80 列帮助菜单。
    pub const UPTIME_HELP: &str = "\
uptime - Show system uptime, active workspaces and live process count

Usage: uptime [-h|--help]

Examples:
  uptime                   Print HH:MM:SS uptime, workspace & proc counts
";

    /// `/bin/uname` 80 列帮助菜单。
    pub const UNAME_HELP: &str = "\
uname - Print ScriptOS system identification

Usage: uname [-a|-s|-r|-m|-h|--help]

Options:
  -s                       Print OS name (default: ScriptOS)
  -r                       Print OS release (0.2)
  -m                       Print machine architecture (riscv64)
  -a                       Print all fields (ScriptOS 0.2 riscv64 HiveBase)
  -h | --help              Show this help message

Examples:
  uname                    Print ScriptOS
  uname -a                 Print ScriptOS 0.2 riscv64 HiveBase
";

    /// `df` `/mnt/disk` 容量（KiB）计算 helper（host 可测；0 块或无效返回 `None` 表示 `unavailable`）。
    pub const fn disk_capacity_kib(blocks: u64, block_size: u64) -> Option<u64> {
        if blocks == 0 || block_size == 0 {
            return None;
        }
        Some(blocks.saturating_mul(block_size) / 1024)
    }

    /// `free` 内存池汇总计算结果（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FreeSummary {
        pub block_total: u32,
        pub block_used: u32,
        pub block_free: u32,
        pub block_total_mib: u64,
        pub block_used_mib: u64,
        pub block_free_mib: u64,
        pub page_total: u32,
        pub page_used: u32,
        pub page_free: u32,
        pub page_total_kib: u64,
        pub page_used_kib: u64,
        pub page_free_kib: u64,
        pub reserved_pages: u32,
        pub committed_pages: u32,
        pub capacity_pages: u32,
        pub avail_commit_pages: u32,
        pub committed_kib: u64,
        pub capacity_kib: u64,
        pub avail_commit_kib: u64,
    }

    impl FreeSummary {
        pub const fn from_mem_info(info: &sos_services::mm_protocol::MemInfo) -> Self {
            let block_free = info.block_total.saturating_sub(info.block_used);
            let block_kib = info.block_bytes_kib as u64;
            let page_free = info.page_total.saturating_sub(info.page_used);
            let page_kib = info.page_bytes_kib as u64;
            let reserved_pages = info.reserved_pages as u32;
            let committed_pages = info.committed_pages as u32;
            let capacity_pages = info.capacity_pages as u32;
            let avail_commit_pages = capacity_pages.saturating_sub(committed_pages);
            Self {
                block_total: info.block_total,
                block_used: info.block_used,
                block_free,
                block_total_mib: (info.block_total as u64).saturating_mul(block_kib) / 1024,
                block_used_mib: (info.block_used as u64).saturating_mul(block_kib) / 1024,
                block_free_mib: (block_free as u64).saturating_mul(block_kib) / 1024,
                page_total: info.page_total,
                page_used: info.page_used,
                page_free,
                page_total_kib: (info.page_total as u64).saturating_mul(page_kib),
                page_used_kib: (info.page_used as u64).saturating_mul(page_kib),
                page_free_kib: (page_free as u64).saturating_mul(page_kib),
                reserved_pages,
                committed_pages,
                capacity_pages,
                avail_commit_pages,
                committed_kib: (committed_pages as u64).saturating_mul(page_kib),
                capacity_kib: (capacity_pages as u64).saturating_mul(page_kib),
                avail_commit_kib: (avail_commit_pages as u64).saturating_mul(page_kib),
            }
        }
    }

    /// `/bin/uname` 解析结果（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum UnameCmd {
        Help,
        Print(u8),
    }

    pub const UNAME_FLAG_S: u8 = 1 << 0;
    pub const UNAME_FLAG_R: u8 = 1 << 1;
    pub const UNAME_FLAG_M: u8 = 1 << 2;
    pub const UNAME_FLAG_H: u8 = 1 << 3;
    pub const UNAME_FLAG_ALL: u8 = UNAME_FLAG_S | UNAME_FLAG_R | UNAME_FLAG_M | UNAME_FLAG_H;

    /// 解析 `uname [-a|-s|-r|-m|-h|--help]`（支持组合短选项如 `-sr`；非法参数返回该参数切片）。
    pub fn parse_uname_args<'a>(args: &[&'a str]) -> Result<UnameCmd, &'a str> {
        if args.is_empty() {
            return Ok(UnameCmd::Print(UNAME_FLAG_S));
        }
        let mut mask = 0u8;
        for &arg in args {
            if arg == "--help" {
                return Ok(UnameCmd::Help);
            }
            if !arg.starts_with('-') || arg.len() < 2 {
                return Err(arg);
            }
            for &b in &arg.as_bytes()[1..] {
                match b {
                    b'h' => return Ok(UnameCmd::Help),
                    b's' => mask |= UNAME_FLAG_S,
                    b'r' => mask |= UNAME_FLAG_R,
                    b'm' => mask |= UNAME_FLAG_M,
                    b'a' => mask |= UNAME_FLAG_ALL,
                    _ => return Err(arg),
                }
            }
        }
        if mask == 0 {
            mask = UNAME_FLAG_S;
        }
        Ok(UnameCmd::Print(mask))
    }

    /// 按位图格式化 `uname` 输出行（含尾换行，写入 `out` 并返回字节数，host 可测）。
    pub fn format_uname(mask: u8, out: &mut [u8; 64]) -> usize {
        let fields: [(u8, &[u8]); 4] = [
            (UNAME_FLAG_S, b"ScriptOS"),
            (UNAME_FLAG_R, b"0.2"),
            (UNAME_FLAG_M, b"riscv64"),
            (UNAME_FLAG_H, b"HiveBase"),
        ];
        let mut pos = 0usize;
        for (bit, text) in fields {
            if mask & bit == 0 {
                continue;
            }
            if pos > 0 && pos < out.len() {
                out[pos] = b' ';
                pos += 1;
            }
            let take = text.len().min(out.len().saturating_sub(pos));
            out[pos..pos + take].copy_from_slice(&text[..take]);
            pos += take;
        }
        if pos < out.len() {
            out[pos] = b'\n';
            pos += 1;
        }
        pos
    }

    /// `cd` 目标规划（host 可测；纯状态与路径决策，与 VFS `stat` 解耦）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CdPlan {
        Help,
        /// 裸 `cd`：优先 `/data`，不存在或非目录时回退 `/`。
        DefaultDataOrRoot,
        /// `cd -`：切换至 `OLDPWD` 并在成功后打印新目录。
        Previous,
        /// 常规 `cd <path>`。
        Path,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CdErr {
        OldpwdNotSet,
        PathTooLong,
    }

    /// 根据参数与当前 `cwd`/`oldpwd` 决定 `cd` 目标路径写入 `out`（`DefaultDataOrRoot` 写 `b"/data"`，
    /// 调用方若 stat `/data` 失败再回退 `b"/"`）。
    pub fn plan_cd(
        cwd: &[u8],
        oldpwd: &[u8],
        arg: &[u8],
        out: &mut [u8; SHELL_PATH_MAX],
    ) -> Result<(CdPlan, usize), CdErr> {
        if arg.is_empty() {
            let def = b"/data";
            out[..def.len()].copy_from_slice(def);
            return Ok((CdPlan::DefaultDataOrRoot, def.len()));
        }
        let mut unq = [0u8; SHELL_PATH_MAX];
        let Some(unq_len) = unquote_single(arg, &mut unq) else {
            return Err(CdErr::PathTooLong);
        };
        let clean = &unq[..unq_len];
        if is_help_opt_bytes(clean) {
            return Ok((CdPlan::Help, 0));
        }
        if clean == b"-" {
            if oldpwd.is_empty() {
                return Err(CdErr::OldpwdNotSet);
            }
            let n = oldpwd.len().min(out.len());
            out[..n].copy_from_slice(&oldpwd[..n]);
            return Ok((CdPlan::Previous, n));
        }
        let n = resolve_path(cwd, clean, out);
        if n == 0 {
            return Err(CdErr::PathTooLong);
        }
        Ok((CdPlan::Path, n))
    }

    /// `/bin/lore` 80 列分组帮助菜单。
    pub const LORE_HELP: &str = "\
lore - WorkspaceOverlay, branches, trash & CAS sync

Usage: lore <subcommand> [args...]

Overlay & Branches:
  status                        Show branch, dirty count, spaces & volume
  commit                        Flush dirty overlay entries to Lore CAS
  discard                       Drop uncommitted overlay entries in O(1)
  gc                            Reclaim dead CAS blobs & compact arenas
  branches                      List active Lore branches
  checkout <branch>             Switch / to an existing branch
  merge <branch>                Merge <branch> into current (.lww LWW)
  log [branch]                  Show tip commit sequence of branch

Workspace Lifecycle:
  init <mode> <tpl> <dst> [pfx] Init branch (full-copy|shared-base|seed-copy)
  fork <child>                  Fork current overlay view to child branch
  handoff <br>:<src> <dst>      Zero-copy file handoff across branches
  trash list                    List archived workspaces in /trash
  trash delete <branch>         Archive branch read-only under /trash
  trash restore <name> [dst]    Restore archived branch from /trash
  trash purge <name>            Permanently remove archived branch

Sync, Archives & Shadows:
  sync mark <path> <class>      Mark path as 'sync' or 'local-only'
  sync class <path>             Query effective sync class of a path
  sync list                     List configured sync class markers
  sync export-delta <s> <b> <f> Export incremental CAS delta to file
  sync import-delta <f> <br>    Verify & import CAS delta into branch
  sync serve-ws <ws> [br]       Serve incremental CAS delta over ws_chan
  sync pull-ws <ws> <br>        Pull incremental CAS delta over ws_chan
  sync serve-net [br]           Serve incremental CAS delta over service-net
  sync pull-net <br>            Pull incremental CAS delta over service-net
  archive export <dst> [branch] Export portable .sosa archive
  archive import <src> <branch> Verify & import .sosa archive
  shadow list|mount|drop        Manage read-only remote /shadow views

OCI Container Images (E3):
  oci pack-tar <dir> <dst.tar>  Pack VFS directory into USTAR layer tar
  oci ingest <dst.ocim> <tars>  Stitch OCI tar layers into Lore CAS + EROFS
  oci inspect <ocim> [path]     Inspect .ocim superblock, chunks or dir
  oci cat <ocim> <inner_path>   Stream file from .ocim via sparse checkout

Examples:
  lore status                   Inspect branch & dirty overlay state
  lore commit                   Persist edits under /data
  lore fork dev && lore checkout dev
";

    /// `/bin/caps` 80 列分组帮助菜单。
    pub const CAPS_HELP: &str = "\
caps - Principal & scoped Grant Table, /safe leases, templates & policy

Usage: caps [pid | <subcommand> [args...]]

Principal, Scoped Grants & /safe Leases:
  [pid]                         Show global capability set (default: shell)
  grants [pid]                  Show 4-tuple Principal & scoped GrantTable
  grant-path <p> <r|w|rw|s> [ms] [depth] [pid]  Grant path-prefix scope
  revoke-path <p> [r|w|rw|s] [pid]              Revoke path-prefix scope
  grant-svc <tag> <cap> [ms] [depth] [pid]      Grant service-tag scope
  revoke-svc <tag> [cap] [pid]                  Revoke service-tag scope
  grant-safe [ms]               Grant timeboxed /safe lease (def 10000ms)
  revoke-safe                   Revoke shell's /safe lease immediately
  grant-pkg-safe <pkg> <ms>     Grant timeboxed /safe/<pkg> lease
  revoke-pkg-safe <pkg>         Revoke package's /safe/<pkg> lease

Templates & System Policy:
  template list                 List built-in & custom .cap templates
  template load <path>          Load a declarative .cap template file
  template apply <name> [pid]   Apply template to process (default: shell)
  system status                 Show max_safe_ttl, user_caps & exp flag
  system set-max-safe-ttl <ms>  Update /safe lease upper bound
  system set-user-caps <mask>   Set default capability mask for user apps
  system set-ws-quota <id> <n>  Set max 2 MiB grow blocks for ws <id>
  system set-experimental <m>   Toggle experimental IPC ops (on|off)

Isolation Self-Tests:
  check-handle                  Verify ABA handles & kernel cap boundary
  check-grant                   Verify ADR-T4/T5 Grants & rollback immunity
  check-commit                  Verify PIE ASLR & no-overcommit ledger
  check-threads                 Verify 1:1 threads, Futex, TLS & coroutines
  supervise-fault <svc>         Inject fault & verify supervision recovery
  system probe                  Run 6 adversarial SystemTicket checks
  probe-stack-grow              Test K2 on-demand elastic stack growth
  probe-stack-overflow          Trigger hardware guard page fault
  probe-mmio / probe-ramdisk    Verify Sv39 device/ramdisk isolation
  probe-pkg-cache               Verify U=0 package catalog isolation

Examples:
  caps grants                   Inspect Principal & active scoped Grants
  caps grant-path /data/app rw  Grant /data/app RW prefix to shell
  caps template apply readonly  Drop write capability on shell
";

    /// `/bin/top` 80 列分组帮助菜单。
    pub const TOP_HELP: &str = "\
top - Live 80x24 Workspace & S3 Process Telemetry Monitor

Usage: top [options]

Options:
  (none)                   Enter live interactive full-screen mode (1000 ms)
  -b | --batch             Plain 80x24 snapshot to stdout (default: 1 frame)
  -n <count>               Stop cleanly after <count> frames (>= 1)
  -d <ms>                  Refresh interval in ms (100..=10000, def: 1000)
  -h | --help | help       Show this help message

Interactive Keys:
  q / Ctrl-C               Quit and restore terminal screen & cursor
  s                        Cycle process sort (pid -> sys -> ipc -> pages)
  j / k / Up / Down        Move workspace selection cursor
  f                        Freeze or thaw selected background workspace
  r                        Force immediate full-screen refresh
  h / ?                    Toggle footer key legend

Examples:
  top                      Start live auto-refreshing system monitor
  top -b | wc -l           Capture 24-line plain snapshot in a pipeline
  top -n 2 -d 150          Run 2 live diff frames at 150 ms and exit
";

    /// `/bin/ps` 80 列分组帮助菜单。
    pub const PS_HELP: &str = "\
ps - Process & thread list, IPC schemas, PIE ASLR maps & telemetry

Usage: ps [subcommand]

Subcommands:
  (none)                   List active processes in this workspace
  threads | -t [pid]       List 1:1 kernel threads, states, weights & ISA
  ipc | -i                 Show IPC-Reg tri-modal schemas & driver contracts
  stats | -s [pid]         Show S3 kernel syscall/IPC/page/cap/weight stats
  maps | -m [pid]          Show ADR-T7 PIE ASLR load base & stack commit

Examples:
  ps                       List running services and user processes
  ps threads               Inspect active 1:1 kernel threads & IsaTag
  ps ipc                   Inspect service opcodes and channel tags
  ps stats 9               Show live telemetry for shell (pid 9)
  ps maps                  Inspect randomized PIE bases & entropy status
";

    /// `/bin/kill` 80 列帮助菜单。
    pub const KILL_HELP: &str = "\
kill - Terminate a running user process or background job

Usage: kill <pid | %job_id>

Targets:
  <pid>                    Terminate user process by PID (protected <= 9)
  %<job_id>                Terminate background job by Shell job ID
  -h | --help              Show this help message

Examples:
  kill 11                  Terminate user process pid 11
  kill %1                  Terminate background job [1]
";

    /// Shell `pkg` 内建命令 80 列分组帮助菜单。
    pub const PKG_HELP: &str = "\
pkg - Cordis declarative package graph manager

Usage: pkg <subcommand> [args...]

Subcommands:
  list                     List visible catalog packages & admission state
  apply <graph-file>       Atomically apply a verified package graph
  export <dest-path>       Export active multi-realm graph to a file
  install [-q|--quarantine] <bin> <spec> <ver> [prov|-] [deps|-] [caps|-]
                           Install ELF/WASM binary into persistent Lore CAS
  verify <spec[@ver]> [args...]
                           Trial dynamic package in isolated quarantine VM
  uninstall <spec[@ver]>   Remove an inactive dynamic package from Lore CAS
  action [subcmd]          Manage /bin ActionView (list|bind|unbind|clear)

Examples:
  pkg list                   Show available, active & quarantined packages
  pkg install -q /mnt/disk/u.elf community/u 1.0 - - fs_read
  pkg verify community/u@1.0
  pkg apply /mnt/disk/app.graph
";

    /// Shell `mount` 内建帮助菜单。
    pub const MOUNT_HELP: &str = "\
mount - Manage runtime dynamic VFS mounts under /mnt

Usage:
  mount                                List active dynamic & /mnt/disk mounts
  mount ramfs /mnt/<name> [ro|rw]      Mount ephemeral ramfs at /mnt/<name>
  mount bind <src> /mnt/<name> [ro|rw] Bind-mount directory at /mnt/<name>
  mount disk [ro|rw]                   Mount or remount /mnt/disk (FAT32)
";

    /// Shell `umount` 内建帮助菜单。
    pub const UMOUNT_HELP: &str = "\
umount - Unmount a dynamic /mnt/<name> or /mnt/disk mount

Usage: umount </mnt/name | /mnt/disk>
";

    /// `/bin/run` 80 列分组帮助菜单。
    pub const RUN_HELP: &str = "\
run - Execute built-in demos, PIE ELF binaries, or .wasm modules

Usage: run <target> [args...]

Targets:
  hello                    Run the built-in Cordis hello package
  crash                    Run fault-isolation demo (triggers trap)
  echo [text...]           Run sealed /bin/echo with word-split args
  wasm                     Run the built-in WebAssembly demo module
  net                      Run on-demand network channel benchmark
  </vfs/path> [args...]    Execute a PIE ELF or .wasm file from VFS

Examples:
  run hello                Launch the Cordis hello demo
  run /mnt/disk/pie_demo.elf   Run a 4 KiB W^X PIE ELF from /mnt/disk
  run /mnt/disk/wasi_demo.wasm greet world
";

    /// `/bin/env` 80 列分组帮助菜单（ADR-T1 轻量三层版本化环境变量）。
    pub const ENV_HELP: &str = "\
env - Inspect and manage 3-tier versioned workspace environment (ADR-T1)

Usage:
  env [-i] [-u KEY]... [KEY=VAL]... Print effective (or modified) snapshot
  env status                        Show Base rev, counts & overlay diff
  env base                          Print Workspace Base (/pkg/@env)
  env get <KEY>                     Print value of KEY from snapshot
  env set <KEY=VAL...>              CAS-update Workspace Base in Lore tree
  env unset <KEY...>                CAS-remove keys from Workspace Base
  env commit                        Promote session effective env to Base

Examples:
  env | grep PATH                   Filter canonical read-only env snapshot
  env set APP_ENV=prod              Persist APP_ENV in branch Base
  export DEBUG=1 && env status      Inspect session overlay vs Base
";

    /// `/bin/ifconfig` 80 列分组帮助菜单。
    pub const IFCONFIG_HELP: &str = "\
ifconfig - Inspect and configure ScriptOS network interface & channels

Usage:
  ifconfig [eth0|status]            Show NIC state, MAC, IPv4/GW/DNS & stats
  ifconfig [eth0] up | down         Bring logical network link up or down
  ifconfig inet <ip>/<prefix>       Configure IPv4 CIDR (e.g. 10.0.2.15/24)
  ifconfig gw <ip>                  Configure default IPv4 gateway
  ifconfig dns <ip>                 Configure default DNS resolver IPv4
  ifconfig chan <virtio|simulated>  Hot-switch active L2 network channel
  ifconfig arp [flush]              Show or flush L2 ARP neighbor cache

Examples:
  ifconfig                          Inspect eth0 address, channel & stats
  ifconfig chan simulated           Switch to simulated VirtualPeer channel
  ifconfig inet 10.0.2.15/24        Set eth0 IPv4 address and /24 prefix
";

    /// `/bin/ping` 80 列分组帮助菜单。
    pub const PING_HELP: &str = "\
ping - Send ICMPv4 Echo Request probes via service-net

Usage: ping [-c <count>] [-W <timeout_ms>] [-s <bytes>] <host|ipv4>

Options:
  -c <count>             Number of probes to send (1..=64, default: 4)
  -W <timeout_ms>        Per-probe timeout in ms (50..=15000, def: 1000)
  -s <bytes>             ICMP payload size in bytes (0..=512, default: 32)
  -h | --help            Show this help message

Examples:
  ping -c 2 10.0.2.2     Probe default gateway with 2 ICMP packets
  ping -c 1 example.sos  Resolve hostname via DNS and send 1 probe
";

    /// `/bin/dns` 80 列分组帮助菜单。
    pub const DNS_HELP: &str = "\
dns - Resolve IPv4 hostnames and manage service-net DNS cache

Usage:
  dns <hostname> [@<server_ip>]     Resolve IPv4 A/CNAME record
  dns cache                         List active cached DNS entries & TTLs
  dns flush                         Flush dynamic DNS cache entries
  dns server [ipv4]                 Show or update default DNS server IPv4

Examples:
  dns example.sos                   Resolve example.sos via configured DNS
  dns api.sos @10.0.2.3             Query specific DNS server IPv4
  dns cache                         Inspect cached A records and TTLs
";

    /// `/bin/curl` 80 列分组帮助菜单。
    pub const CURL_HELP: &str = "\
curl - Minimal zero-heap HTTP/1.x client over service-net

Usage: curl [options] <http://host[:port][/path]>

Options:
  -s | --silent          Quiet mode (suppress save summary on -o)
  -i | --include         Include HTTP response headers in output
  -I | --head            Send HTTP HEAD request and print headers only
  -f | --fail            Exit with status 22 on HTTP 4xx/5xx responses
  -m <timeout_ms>        Request timeout in ms (100..=30000, def: 3000)
  -o <path>              Write response to VFS file instead of stdout
  -h | --help            Show this help message

Examples:
  curl -s http://example.sos/ | grep ScriptOS
  curl -I http://example.sos/status
  curl -s -o /tmp/status.json http://example.sos/status
";

    /// `/bin/netstat` 80 列分组帮助菜单。
    pub const NETSTAT_HELP: &str = "\
netstat - Show service-net channel throughput and protocol statistics

Usage: netstat [-a|-i|-h|--help]

Options:
  (none)                 Print compact channel throughput line (bps)
  -a | --all | -i        Print full NIC, IPv4, RX/TX & protocol tables
  -h | --help            Show this help message

Examples:
  netstat                Print compact throughput summary
  netstat -a             Inspect full eth0, ICMP/DNS/TCP & cache tables
";

    /// `/bin/shell` 80 列分组帮助菜单（ADR-T6 可重入多会话 Shell）。
    pub const SHELL_HELP: &str = "\
shell - Reentrant ScriptOS interactive & script command interpreter

Usage:
  shell [-i]
  shell -c <command> [args...]
  shell <script.sos> [args...]
  shell -h | --help

Options:
  -i                     Start an interactive subshell session (default)
  -c <command>           Execute command string in isolated child session
  -h | --help            Show this help message

Notes:
  Up to 4 concurrent shell sessions (1 top-level + 3 nested subshells).
  Child shells inherit cwd & env snapshot into an isolated Session Overlay.
  Use 'exit [code]' or Ctrl-D to leave current session; 'shutdown' halts OS.
";

    /// `/bin/shutdown` 80 列分组帮助菜单（ADR-T6 显式整机关机工具）。
    pub const SHUTDOWN_HELP: &str = "\
shutdown - Orderly system service teardown and SBI SRST poweroff

Usage: shutdown [-P | --poweroff] [now] | -h | --help

Options:
  (none) | now           Drain all workspaces, flush disks & power off
  -P | --poweroff        Explicitly request full system poweroff
  -h | --help | help     Show this help message
";

    /// Shell `poweroff` 内建命令 80 列帮助菜单（全机多 Workspace 优雅刷盘下电）。
    pub const POWEROFF_HELP: &str = "\
poweroff - Gracefully drain all workspaces, flush disks & power off OS

Usage: poweroff [now | -P | -h | --help]

Options:
  (none) | now | -P      Flush history, VFS & VirtIO across workspaces & halt
  -h | --help | help     Show this help message
";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ShellCliMode<'a> {
        Help,
        Interactive,
        Command {
            script: &'a str,
            args_start: usize,
        },
        ScriptFile {
            path: &'a str,
            args_start: usize,
        },
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ShellArgErr {
        MissingCommandString,
        UnknownOption,
    }

    /// 解析 `/bin/shell` 启动参数切片（不含 `argv[0]` 程序名；纯 `no_std`，host 可测）。
    pub fn parse_shell_args<'a>(args: &[&'a str]) -> Result<ShellCliMode<'a>, ShellArgErr> {
        if args.is_empty() {
            return Ok(ShellCliMode::Interactive);
        }
        match args[0] {
            "-h" | "--help" => {
                if args.len() == 1 {
                    Ok(ShellCliMode::Help)
                } else {
                    Err(ShellArgErr::UnknownOption)
                }
            }
            "-i" => {
                if args.len() == 1 {
                    Ok(ShellCliMode::Interactive)
                } else {
                    Err(ShellArgErr::UnknownOption)
                }
            }
            "-c" => {
                let Some(&cmd_str) = args.get(1) else {
                    return Err(ShellArgErr::MissingCommandString);
                };
                Ok(ShellCliMode::Command {
                    script: cmd_str,
                    args_start: 2,
                })
            }
            s if s.starts_with('-') => Err(ShellArgErr::UnknownOption),
            path => Ok(ShellCliMode::ScriptFile {
                path,
                args_start: 1,
            }),
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ShutdownCmd {
        Help,
        PowerOff,
    }

    /// 解析 `poweroff` / `/bin/shutdown` 参数切片（不含 `argv[0]`；`-h` 固定为帮助而非 halt，避免误关机）。
    pub fn parse_shutdown_args(args: &[&str]) -> Result<ShutdownCmd, ()> {
        match args {
            []
            | ["now"]
            | ["-P"]
            | ["--poweroff"]
            | ["-P", "now"]
            | ["--poweroff", "now"]
            | ["now", "-P"]
            | ["now", "--poweroff"] => Ok(ShutdownCmd::PowerOff),
            ["-h"] | ["--help"] | ["help"] => Ok(ShutdownCmd::Help),
            _ => Err(()),
        }
    }

    /// `/bin/lsdev` 80 列分组帮助菜单（ADR-T9 设备拓扑与中断观测工具）。
    pub const LSDEV_HELP: &str = "\
lsdev - Inspect FDT hardware topology, user-space drivers & PLIC IRQs

Usage: lsdev [-v | --verbose | -h | --help]

Options:
  (none)                 Show compact FDT device, owner, driver & IRQ table
  -v | --verbose         Include VirtIO MMIO version and device_id columns
  -h | --help | help     Show this help message
";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum LsdevCmd {
        Help,
        List { verbose: bool },
    }

    /// 解析 `/bin/lsdev` 参数切片（不含 `argv[0]`，host 可测）。
    pub fn parse_lsdev_args(args: &[&str]) -> Result<LsdevCmd, ()> {
        match args {
            [] => Ok(LsdevCmd::List { verbose: false }),
            ["-v"] | ["--verbose"] => Ok(LsdevCmd::List { verbose: true }),
            ["-h"] | ["--help"] | ["help"] => Ok(LsdevCmd::Help),
            _ => Err(()),
        }
    }

    /// 将 `shared::dev_info::DEV_CLASS_*` 映射为紧凑人类可读类名。
    pub const fn dev_class_label(class: u8) -> &'static str {
        match class {
            shared::dev_info::DEV_CLASS_PLIC => "riscv-plic",
            shared::dev_info::DEV_CLASS_UART => "uart16550",
            shared::dev_info::DEV_CLASS_VIRTIO_BLK => "virtio-blk",
            shared::dev_info::DEV_CLASS_VIRTIO_NET => "virtio-net",
            shared::dev_info::DEV_CLASS_VIRTIO_OTHER => "virtio-dev",
            _ => "unknown",
        }
    }

    /// 将 `DevEntryInfo::owner_ws` 映射为简短归属标签（当 `< DEV_OWNER_NONE` 时调用方追加工作区编号）。
    pub const fn dev_owner_label(owner_ws: u8) -> &'static str {
        match owner_ws {
            shared::dev_info::DEV_OWNER_HS => "hs",
            shared::dev_info::DEV_OWNER_NONE => "unassigned",
            _ => "ws",
        }
    }

    /// 解析点分十进制 IPv4 地址（严格 4 段 `0..=255`，拒绝前导零歧义外空段，host 可测）。
    pub fn parse_ipv4_addr(s: &str) -> Option<[u8; 4]> {
        let mut out = [0u8; 4];
        let mut parts = s.split('.');
        for slot in &mut out {
            let seg = parts.next()?;
            if seg.is_empty() || seg.len() > 3 || !seg.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            if seg.len() > 1 && seg.starts_with('0') {
                return None;
            }
            let mut val = 0u16;
            for b in seg.bytes() {
                val = val * 10 + u16::from(b - b'0');
            }
            if val > 255 {
                return None;
            }
            *slot = val as u8;
        }
        if parts.next().is_some() {
            return None;
        }
        Some(out)
    }

    /// 解析 `<ipv4>/<prefix>` CIDR（`prefix` 位于 `0..=32`，拒绝 `0.0.0.0`，host 可测）。
    pub fn parse_ipv4_cidr(s: &str) -> Option<([u8; 4], u8)> {
        let (ip_str, pfx_str) = s.split_once('/')?;
        let ip = parse_ipv4_addr(ip_str)?;
        if ip == [0, 0, 0, 0] || pfx_str.is_empty() || pfx_str.len() > 2 {
            return None;
        }
        if !pfx_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut pfx = 0u16;
        for b in pfx_str.bytes() {
            pfx = pfx * 10 + u16::from(b - b'0');
        }
        if pfx > 32 {
            return None;
        }
        Some((ip, pfx as u8))
    }

    /// 解析后的 HTTP URL（纯切片借用，零堆分配，host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ParsedHttpUrl<'a> {
        pub host: &'a str,
        pub port: u16,
        pub path: &'a str,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HttpUrlErr {
        UnsupportedHttps,
        InvalidUrl,
    }

    /// 解析 `http://host[:port][/path]`（允许省略 `http://`，拒绝 `https://` 或其他 scheme，host 可测）。
    pub fn parse_http_url(raw: &str) -> Result<ParsedHttpUrl<'_>, HttpUrlErr> {
        if raw.is_empty() {
            return Err(HttpUrlErr::InvalidUrl);
        }
        let rest = if let Some(after) = raw.strip_prefix("http://") {
            after
        } else if raw.starts_with("https://") {
            return Err(HttpUrlErr::UnsupportedHttps);
        } else if raw.contains("://") {
            return Err(HttpUrlErr::InvalidUrl);
        } else {
            raw
        };
        let (authority, path) = match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, "/"),
        };
        if authority.is_empty() || authority.contains([' ', '\t', '@']) {
            return Err(HttpUrlErr::InvalidUrl);
        }
        let (host, port) = if let Some((h, p_str)) = authority.rsplit_once(':') {
            if h.is_empty() || p_str.is_empty() || p_str.len() > 5 {
                return Err(HttpUrlErr::InvalidUrl);
            }
            let mut p = 0u32;
            for b in p_str.bytes() {
                if !b.is_ascii_digit() {
                    return Err(HttpUrlErr::InvalidUrl);
                }
                p = p * 10 + u32::from(b - b'0');
            }
            if p == 0 || p > 65535 {
                return Err(HttpUrlErr::InvalidUrl);
            }
            (h, p as u16)
        } else {
            (authority, 80u16)
        };
        if host.len() > 127 || path.len() > 380 {
            return Err(HttpUrlErr::InvalidUrl);
        }
        Ok(ParsedHttpUrl { host, port, path })
    }

    /// `/bin/ping` 解析结果（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct PingOpts<'a> {
        pub target: &'a str,
        pub count: u16,
        pub timeout_ms: u32,
        pub payload_len: usize,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum PingCmd<'a> {
        Help,
        Run(PingOpts<'a>),
    }

    pub fn parse_ping_args<'a>(args: &[&'a str]) -> Result<PingCmd<'a>, ()> {
        if args.is_empty() {
            return Err(());
        }
        let mut count: u16 = 4;
        let mut timeout_ms: u32 = 1000;
        let mut payload_len: usize = 32;
        let mut target: Option<&'a str> = None;
        let mut i = 0usize;
        while i < args.len() {
            match args[i] {
                "-h" | "--help" => return Ok(PingCmd::Help),
                "help" if i == 0 && args.len() == 1 => return Ok(PingCmd::Help),
                "-c" => {
                    let val = args.get(i + 1).ok_or(())?;
                    let n = parse_pos_u32(val).ok_or(())?;
                    if n > 64 {
                        return Err(());
                    }
                    count = n as u16;
                    i += 2;
                }
                "-W" => {
                    let val = args.get(i + 1).ok_or(())?;
                    let ms = parse_pos_u32(val).ok_or(())?;
                    timeout_ms = ms.clamp(50, 15_000);
                    i += 2;
                }
                "-s" => {
                    let val = args.get(i + 1).ok_or(())?;
                    let sz = if *val == "0" {
                        0
                    } else {
                        parse_pos_u32(val).ok_or(())? as usize
                    };
                    if sz > 512 {
                        return Err(());
                    }
                    payload_len = sz;
                    i += 2;
                }
                s if !s.starts_with('-') && target.is_none() => {
                    target = Some(s);
                    i += 1;
                }
                _ => return Err(()),
            }
        }
        Ok(PingCmd::Run(PingOpts {
            target: target.ok_or(())?,
            count,
            timeout_ms,
            payload_len,
        }))
    }

    /// `/bin/dns` 解析结果（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DnsCmd<'a> {
        Help,
        Cache,
        Flush,
        ServerGet,
        ServerSet([u8; 4]),
        Resolve {
            host: &'a str,
            server: [u8; 4],
        },
    }

    pub fn parse_dns_args<'a>(args: &[&'a str]) -> Result<DnsCmd<'a>, ()> {
        match args {
            [] | ["-h" | "--help" | "help"] => Ok(DnsCmd::Help),
            ["cache"] => Ok(DnsCmd::Cache),
            ["flush"] => Ok(DnsCmd::Flush),
            ["server"] => Ok(DnsCmd::ServerGet),
            ["server", ip_str] => Ok(DnsCmd::ServerSet(parse_ipv4_addr(ip_str).ok_or(())?)),
            [host] if !host.starts_with('-') && !host.starts_with('@') => Ok(DnsCmd::Resolve {
                host,
                server: [0, 0, 0, 0],
            }),
            [host, srv] if !host.starts_with('-') && srv.starts_with('@') => {
                let ip = parse_ipv4_addr(&srv[1..]).ok_or(())?;
                Ok(DnsCmd::Resolve { host, server: ip })
            }
            [srv, host] if srv.starts_with('@') && !host.starts_with('-') => {
                let ip = parse_ipv4_addr(&srv[1..]).ok_or(())?;
                Ok(DnsCmd::Resolve { host, server: ip })
            }
            _ => Err(()),
        }
    }

    /// `/bin/curl` 解析结果（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CurlOpts<'a> {
        pub url: ParsedHttpUrl<'a>,
        pub silent: bool,
        pub include_headers: bool,
        pub head_only: bool,
        pub fail_on_error: bool,
        pub timeout_ms: u32,
        pub out_path: Option<&'a str>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CurlCmd<'a> {
        Help,
        Run(CurlOpts<'a>),
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CurlArgErr {
        UnsupportedHttps,
        InvalidUrl,
        Usage,
    }

    pub fn parse_curl_args<'a>(args: &[&'a str]) -> Result<CurlCmd<'a>, CurlArgErr> {
        if args.is_empty() {
            return Err(CurlArgErr::Usage);
        }
        let mut silent = false;
        let mut include_headers = false;
        let mut head_only = false;
        let mut fail_on_error = false;
        let mut timeout_ms = 3000u32;
        let mut out_path: Option<&'a str> = None;
        let mut raw_url: Option<&'a str> = None;
        let mut i = 0usize;
        while i < args.len() {
            match args[i] {
                "-h" | "--help" => return Ok(CurlCmd::Help),
                "help" if i == 0 && args.len() == 1 => return Ok(CurlCmd::Help),
                "-s" | "--silent" => {
                    silent = true;
                    i += 1;
                }
                "-i" | "--include" => {
                    include_headers = true;
                    i += 1;
                }
                "-I" | "--head" => {
                    head_only = true;
                    i += 1;
                }
                "-f" | "--fail" => {
                    fail_on_error = true;
                    i += 1;
                }
                "-sI" | "-Is" => {
                    silent = true;
                    head_only = true;
                    i += 1;
                }
                "-si" | "-is" => {
                    silent = true;
                    include_headers = true;
                    i += 1;
                }
                "-sf" | "-fs" => {
                    silent = true;
                    fail_on_error = true;
                    i += 1;
                }
                "-o" => {
                    let p = args.get(i + 1).copied().filter(|s| !s.is_empty()).ok_or(CurlArgErr::Usage)?;
                    out_path = Some(p);
                    i += 2;
                }
                "-m" => {
                    let v = args.get(i + 1).ok_or(CurlArgErr::Usage)?;
                    let ms = parse_pos_u32(v).ok_or(CurlArgErr::Usage)?;
                    timeout_ms = ms.clamp(100, 30_000);
                    i += 2;
                }
                s if !s.starts_with('-') && raw_url.is_none() => {
                    raw_url = Some(s);
                    i += 1;
                }
                _ => return Err(CurlArgErr::Usage),
            }
        }
        let url_str = raw_url.ok_or(CurlArgErr::Usage)?;
        let url = parse_http_url(url_str).map_err(|e| match e {
            HttpUrlErr::UnsupportedHttps => CurlArgErr::UnsupportedHttps,
            HttpUrlErr::InvalidUrl => CurlArgErr::InvalidUrl,
        })?;
        Ok(CurlCmd::Run(CurlOpts {
            url,
            silent,
            include_headers,
            head_only,
            fail_on_error,
            timeout_ms,
            out_path,
        }))
    }

    /// `/bin/netstat` 解析结果（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum NetstatCmd {
        Help,
        Compact,
        Full,
    }

    pub fn parse_netstat_args(args: &[&str]) -> Result<NetstatCmd, ()> {
        match args {
            [] => Ok(NetstatCmd::Compact),
            ["-h" | "--help" | "help"] => Ok(NetstatCmd::Help),
            ["-a" | "--all" | "-i"] => Ok(NetstatCmd::Full),
            _ => Err(()),
        }
    }

    /// about 正文。
    pub const ABOUT_BODY: &str = "ScriptOS - a RISC-V microkernel research OS (QEMU virt): HS hypervisor (hivebase) + VS kernel + 4 KiB W^X PIE service supervision tree (pm/mm/ipc-reg/store/blk/vfs/assembler/net/shell) with capabilities, CoW-snapshot filesystem and dynamic workspaces\n";
    /// about 尾句（不指向 demo）。
    pub const ABOUT_TAIL: &str = "try 'help' (command groups) and 'feat' (feature list)\n";
    /// feat 各行（含 wc；尾句不指向 demo）。
    pub const FEAT_LINES: &[&str] = &[
        "ScriptOS features:\n",
        "  fs:      ls/du/lz4/cat/mkdir/rm/write/wc/head/tail/touch/cmp/blake3sum/find/cp/mv + snapshot/rollback + lore (lorefs CoW snapshots at /, tmpfs at /tmp)\n",
        "  threads: 1:1 SMP kernel threads + Futex + dual-track coroutines + multi-threaded grep/blake3sum/sort/du/lz4/stress (ADR-T10)\n",
        "  env:     env [status|base|set|unset|commit] + export/unset (ADR-T1 3-tier branch-versioned workspace environment)\n",
        "  caps:    caps [pid] - per-process cap snapshots + timeboxed grants + vfs interception + F5 service supervision\n",
        "  crash:   run crash - F1b death records, system survives (isolation)\n",
        "  blk:     blktest - RAM disk shared-block data plane\n",
        "  dev:     lsdev [-v] - FDT hardware topology, PLIC->VSEIP->SYSCALL_IRQ user-space drivers (ADR-T9)\n",
        "  wasm:    wasm executor (env.* + optional WASI Preview 1)\n",
        "  net:     service-net micro-stack (virtio/simulated + ifconfig/ping/dns/curl/netstat + UDP Lore sync)\n",
        "  ws:      ws create [--compute] / list / switch / grow / shrink / freeze / thaw / daemon / destroy\n",
        "try 'help' for the command list\n",
    ];

    // ---- Task M5（D55）：parse_opts + count_lines ----

    /// 选项解析结果：`bits` = 已知选项位图（`known[i]` → bit i）；
    /// `pos` = 第一个位置参数在 argv 中的下标。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ParseOpts {
        pub bits: u32,
        pub pos: usize,
    }

    /// 选项解析错误：未知单字符 / 组合或长选项（v1 不支持）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ParseOptsErr {
        Unknown(u8),
        Combined,
    }

    /// 单破折号短选项、单字符、不支持组合（`-ab`）/长选项/选项带值。
    /// `--` 终止选项。未知选项 → `Unknown`。
    pub fn parse_opts(args: &[&str], known: &[u8]) -> Result<ParseOpts, ParseOptsErr> {
        let mut bits = 0u32;
        let mut i = 0usize;
        while i < args.len() {
            let a = args[i];
            if a == "--" {
                return Ok(ParseOpts { bits, pos: i + 1 });
            }
            if a.as_bytes().first() == Some(&b'-') && a.len() > 1 {
                if a.len() != 2 {
                    return Err(ParseOptsErr::Combined);
                }
                let ch = a.as_bytes()[1];
                match known.iter().position(|&k| k == ch) {
                    Some(idx) if idx < 32 => bits |= 1 << idx,
                    _ => return Err(ParseOptsErr::Unknown(ch)),
                }
                i += 1;
                continue;
            }
            return Ok(ParseOpts { bits, pos: i });
        }
        Ok(ParseOpts { bits, pos: i })
    }

    /// 数 `data` 中的逻辑行数（非空文本无尾换行时末段算 1 行；供 `/bin/more` 使用，host 可测）。
    pub fn pager_line_count(data: &[u8]) -> usize {
        if data.is_empty() {
            return 0;
        }
        let nl = data.iter().filter(|&&b| b == b'\n').count();
        if data[data.len() - 1] == b'\n' {
            nl
        } else {
            nl + 1
        }
    }

    /// 返回 `data` 中 `[start_line, end_line)` 逻辑行对应的字节区间 `(byte_start, byte_end)`（含行尾 `'\n'`，host 可测）。
    pub fn pager_line_slice(data: &[u8], start_line: usize, end_line: usize) -> (usize, usize) {
        if data.is_empty() || start_line >= end_line {
            return (0, 0);
        }
        let mut line = 0usize;
        let mut byte_start = data.len();
        let mut byte_end = data.len();
        if start_line == 0 {
            byte_start = 0;
        }
        for (i, &b) in data.iter().enumerate() {
            if b == b'\n' {
                line += 1;
                if line == start_line && byte_start == data.len() {
                    byte_start = i + 1;
                }
                if line == end_line {
                    byte_end = i + 1;
                    break;
                }
            }
        }
        if byte_start >= byte_end {
            (0, 0)
        } else {
            (byte_start, byte_end)
        }
    }

    /// 数 `data` 中的 `'\n'`（`wc -l`；host 可测）。
    pub fn count_lines(data: &[u8]) -> usize {
        data.iter().filter(|&&b| b == b'\n').count()
    }

    pub fn vfs_err_name(code: u32) -> &'static str {
        use sos_services::vfs_protocol::{
            ERR_BADF, ERR_BADPATH, ERR_CAP_DENIED, ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR,
            ERR_MFILE, ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_NOTDIR, ERR_NOTEMPTY, ERR_ROFS,
            ERR_STORE, ERR_XDEV,
        };
        match code {
            ERR_NOENT => "ENOENT",
            ERR_ISDIR => "EISDIR",
            ERR_NOTDIR => "ENOTDIR",
            ERR_EXISTS => "EEXIST",
            ERR_NOSPC => "ENOSPC",
            ERR_BADPATH => "EINVAL",
            ERR_CAP_DENIED => "CapDenied",
            ERR_INVALID_ARG => "InvalidArg",
            ERR_STORE => "Store",
            ERR_NAMETOOLONG => "ENAMETOOLONG",
            ERR_ROFS => "EROFS",
            ERR_NOTEMPTY => "ENOTEMPTY",
            ERR_XDEV => "EXDEV",
            ERR_BADF => "EBADF",
            ERR_MFILE => "EMFILE",
            _ => "Error",
        }
    }

    /// 面向用户 CLI 的标准可读错误描述（无测试夹具后缀）。
    pub fn vfs_err_msg(code: u32) -> &'static str {
        use sos_services::vfs_protocol::{
            ERR_BADF, ERR_BADPATH, ERR_CAP_DENIED, ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR,
            ERR_MFILE, ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_NOTDIR, ERR_NOTEMPTY, ERR_ROFS,
            ERR_STORE, ERR_XDEV,
        };
        match code {
            ERR_NOENT => "no such file or directory",
            ERR_ISDIR => "is a directory",
            ERR_NOTDIR => "not a directory",
            ERR_EXISTS => "file exists",
            ERR_NOSPC => "no space left on device",
            ERR_BADPATH => "invalid path",
            ERR_CAP_DENIED => "permission denied",
            ERR_INVALID_ARG => "invalid argument",
            ERR_STORE => "I/O error",
            ERR_NAMETOOLONG => "name too long",
            ERR_ROFS => "read-only file system",
            ERR_NOTEMPTY => "directory not empty",
            ERR_XDEV => "cross-device link",
            ERR_BADF => "bad file descriptor",
            ERR_MFILE => "too many open files",
            _ => "I/O error",
        }
    }

    /// 判断路径是否落在 `/safe` 高敏受保护空间内。
    pub fn is_safe_path(path: &str) -> bool {
        path == "/safe" || path.starts_with("/safe/")
    }

    /// 交互式 `ls` 80 列终端宽度常量。
    pub const LS_TERM_WIDTH: usize = 80;

    /// 交互式 `ls` 多列排版几何参数（host 可测）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct LsGrid {
        pub col_width: usize,
        pub cols: usize,
        pub rows: usize,
    }

    /// 计算交互式多列 `ls` 的列宽、列数与行数（host 可测）：
    /// `col_width = (max_entry_len + 2).max(4)`，`cols = (term_width / col_width).max(1)`。
    pub fn compute_ls_grid(entry_count: usize, max_entry_len: usize, term_width: usize) -> LsGrid {
        if entry_count == 0 {
            return LsGrid {
                col_width: 4,
                cols: 1,
                rows: 0,
            };
        }
        let col_width = (max_entry_len + 2).max(4);
        let cols = (term_width / col_width).max(1).min(entry_count);
        let rows = entry_count.div_ceil(cols);
        LsGrid {
            col_width,
            cols,
            rows,
        }
    }

    /// 计算 `ls` 条目的 ANSI 颜色前导码（host 可测）：
    /// - `trash/` 与 `shadow/` 目录（只读空间）：青色 `\x1b[36m`；
    /// - 其余目录：粗体蓝 `\x1b[1;34m`；
    /// - `/bin` 或 `/pkg` 下的可执行文件：绿色 `\x1b[32m`；
    /// - 普通文件：默认色（`None`）。
    pub fn ls_entry_color(dir_path: &str, entry: &[u8], is_dir: bool) -> Option<&'static [u8]> {
        if is_dir {
            let trimmed = entry.strip_suffix(b"/").unwrap_or(entry);
            if trimmed == b"trash" || trimmed == b"shadow" {
                Some(b"\x1b[36m")
            } else {
                Some(b"\x1b[1;34m")
            }
        } else if dir_path == "/bin"
            || dir_path.starts_with("/bin/")
            || dir_path == "/pkg"
            || dir_path.starts_with("/pkg/")
        {
            Some(b"\x1b[32m")
        } else {
            None
        }
    }

    /// M8-1：`head`/`tail` 计数模式。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CountKind {
        Lines,
        Bytes,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct HeadTailSpec {
        pub kind: CountKind,
        pub n: u32,
        pub path_i: usize,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HeadTailErr {
        Unknown(u8),
        Combined,
        NeedValue,
        BadValue,
        Usage,
    }

    /// `[-n N|-c N] [path]`。默认 `-n 10`。无路径时返回 `path_i = None` 供标准输入回落使用。
    pub fn parse_head_tail_opt(
        args: &[&str],
    ) -> Result<(CountKind, u32, Option<usize>), HeadTailErr> {
        let mut kind = CountKind::Lines;
        let mut n = 10u32;
        let mut i = 0usize;
        while i < args.len() {
            let a = args[i];
            if a == "--" {
                i += 1;
                break;
            }
            if a.as_bytes().first() == Some(&b'-') && a.len() > 1 {
                if a.len() != 2 {
                    return Err(HeadTailErr::Combined);
                }
                let ch = a.as_bytes()[1];
                if ch != b'n' && ch != b'c' {
                    return Err(HeadTailErr::Unknown(ch));
                }
                if i + 1 >= args.len() {
                    return Err(HeadTailErr::NeedValue);
                }
                let v = parse_pid(args[i + 1]).ok_or(HeadTailErr::BadValue)?;
                if v == 0 {
                    return Err(HeadTailErr::BadValue);
                }
                kind = if ch == b'c' {
                    CountKind::Bytes
                } else {
                    CountKind::Lines
                };
                n = v as u32;
                i += 2;
                continue;
            }
            break;
        }
        if i == args.len() {
            Ok((kind, n, None))
        } else if i + 1 == args.len() {
            Ok((kind, n, Some(i)))
        } else {
            Err(HeadTailErr::Usage)
        }
    }

    /// `[-n N|-c N] <path>`。默认 `-n 10`。不支持组合/`-n10`。
    pub fn parse_head_tail(args: &[&str]) -> Result<HeadTailSpec, HeadTailErr> {
        let (kind, n, path_i) = parse_head_tail_opt(args)?;
        let path_i = path_i.ok_or(HeadTailErr::Usage)?;
        Ok(HeadTailSpec { kind, n, path_i })
    }

    /// `dd if=<src> of=<dst>`（M8-5；无 bs/count/skip/seek）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DdSpec<'a> {
        pub iff: &'a str,
        pub of: &'a str,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DdErr {
        Usage,
        Unknown,
    }

    pub fn parse_dd<'a>(args: &[&'a str]) -> Result<DdSpec<'a>, DdErr> {
        let mut iff = None;
        let mut of = None;
        for a in args {
            if let Some(v) = a.strip_prefix("if=") {
                if v.is_empty() {
                    return Err(DdErr::Usage);
                }
                iff = Some(v);
            } else if let Some(v) = a.strip_prefix("of=") {
                if v.is_empty() {
                    return Err(DdErr::Usage);
                }
                of = Some(v);
            } else {
                return Err(DdErr::Unknown);
            }
        }
        match (iff, of) {
            (Some(i), Some(o)) => Ok(DdSpec { iff: i, of: o }),
            _ => Err(DdErr::Usage),
        }
    }

    /// 前 `n` 行（含换行；不足则全文；无尾换行的末段算一行）。
    pub fn first_n_lines(data: &[u8], n: usize) -> &[u8] {
        if n == 0 || data.is_empty() {
            return &[];
        }
        let mut seen = 0usize;
        for (i, &b) in data.iter().enumerate() {
            if b == b'\n' {
                seen += 1;
                if seen == n {
                    return &data[..=i];
                }
            }
        }
        data
    }

    /// 后 `n` 行（无尾换行的末段算一行；文件尾换行属于最后一行）。
    pub fn last_n_lines(data: &[u8], n: usize) -> &[u8] {
        if n == 0 || data.is_empty() {
            return &[];
        }
        let mut counted = 0usize;
        let mut i = data.len();
        while i > 0 && counted < n {
            i -= 1;
            if data[i] == b'\n' && i + 1 < data.len() {
                counted += 1;
                if counted == n {
                    return &data[i + 1..];
                }
            }
        }
        data
    }

    /// `data` 中含 `pat` 的行数（无尾换行的末段也算一行）。
    pub fn grep_count(data: &[u8], pat: &[u8]) -> usize {
        if data.is_empty() {
            return 0;
        }
        let mut n = 0usize;
        let mut s = 0usize;
        for (i, &b) in data.iter().enumerate() {
            if b == b'\n' {
                if name_matches(&data[s..i], pat) {
                    n += 1;
                }
                s = i + 1;
            }
        }
        if s < data.len() && name_matches(&data[s..], pat) {
            n += 1;
        }
        n
    }

    /// 行区间（不含 `'\n'`）。返回写入 `out` 的条数。
    pub fn line_spans(data: &[u8], out: &mut [(usize, usize)]) -> usize {
        if data.is_empty() || out.is_empty() {
            return 0;
        }
        let mut n = 0usize;
        let mut s = 0usize;
        for (i, &b) in data.iter().enumerate() {
            if b == b'\n' {
                if n < out.len() {
                    out[n] = (s, i);
                    n += 1;
                }
                s = i + 1;
            }
        }
        if s < data.len() && n < out.len() {
            out[n] = (s, data.len());
            n += 1;
        }
        n
    }

    /// 把 `0..n` 写成按行字节序排列的下标（插入排序；host 可测）。
    pub fn sort_span_order(data: &[u8], spans: &[(usize, usize)], order: &mut [usize]) {
        let n = spans.len().min(order.len());
        for i in 0..n {
            order[i] = i;
        }
        for i in 1..n {
            let mut j = i;
            while j > 0 {
                let a = spans[order[j - 1]];
                let b = spans[order[j]];
                if data[a.0..a.1] <= data[b.0..b.1] {
                    break;
                }
                order.swap(j - 1, j);
                j -= 1;
            }
        }
    }

    /// M8-6：`from`/`to` 等长 1:1 映射。空或长度不等 → None。
    pub fn tr_apply(src: &[u8], from: &[u8], to: &[u8], out: &mut [u8]) -> Option<usize> {
        if from.is_empty() || from.len() != to.len() || src.len() > out.len() {
            return None;
        }
        for (i, &b) in src.iter().enumerate() {
            let mut mapped = b;
            for (j, &f) in from.iter().enumerate() {
                if f == b {
                    mapped = to[j];
                    break;
                }
            }
            out[i] = mapped;
        }
        Some(src.len())
    }

    /// M8-6：1-based 空白分隔字段。n=0 或越界 → 空切片。
    pub fn cut_field(line: &[u8], n: usize) -> &[u8] {
        if n == 0 {
            return &[];
        }
        let mut i = 0usize;
        let mut field = 0usize;
        while i < line.len() {
            while i < line.len() && line[i] == b' ' {
                i += 1;
            }
            if i >= line.len() {
                break;
            }
            let start = i;
            while i < line.len() && line[i] != b' ' {
                i += 1;
            }
            field += 1;
            if field == n {
                return &line[start..i];
            }
        }
        &[]
    }

    /// 相邻相同行使后者丢掉。`keep[i]=true` 表示保留 `spans[i]`。返回保留数。
    pub fn uniq_adjacent(data: &[u8], spans: &[(usize, usize)], keep: &mut [bool]) -> usize {
        let n = spans.len().min(keep.len());
        let mut out = 0usize;
        for i in 0..n {
            let stay = if i == 0 {
                true
            } else {
                let p = spans[i - 1];
                let c = spans[i];
                data[p.0..p.1] != data[c.0..c.1]
            };
            keep[i] = stay;
            if stay {
                out += 1;
            }
        }
        out
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TestKind {
        File,
        Dir,
        Empty,
        Nonempty,
        Eq,
        Ne,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TestSpec {
        pub kind: TestKind,
        pub a: usize,
        pub b: usize,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TestErr {
        Usage,
    }

    /// `test -f|-d|-z|-n <x>` 或 `test <a> =|!= <b>`。
    pub fn parse_test(args: &[&str]) -> Result<TestSpec, TestErr> {
        match args {
            ["-f", _] => Ok(TestSpec {
                kind: TestKind::File,
                a: 1,
                b: 1,
            }),
            ["-d", _] => Ok(TestSpec {
                kind: TestKind::Dir,
                a: 1,
                b: 1,
            }),
            ["-z", _] => Ok(TestSpec {
                kind: TestKind::Empty,
                a: 1,
                b: 1,
            }),
            ["-n", _] => Ok(TestSpec {
                kind: TestKind::Nonempty,
                a: 1,
                b: 1,
            }),
            [_, "=", _] => Ok(TestSpec {
                kind: TestKind::Eq,
                a: 0,
                b: 2,
            }),
            [_, "!=", _] => Ok(TestSpec {
                kind: TestKind::Ne,
                a: 0,
                b: 2,
            }),
            _ => Err(TestErr::Usage),
        }
    }

    #[inline]
    fn is_ws(b: u8) -> bool {
        b == b' ' || b == b'\t'
    }

    /// 检测命令行中是否存在未闭合的单引号或双引号。
    pub fn has_unclosed_quote(line: &[u8]) -> bool {
        let mut quote: Option<u8> = None;
        for &b in line {
            match quote {
                None if b == b'"' || b == b'\'' => quote = Some(b),
                Some(q) if b == q => quote = None,
                _ => {}
            }
        }
        quote.is_some()
    }

    /// 去除单个原始词外围成对的单/双引号（若内部无提前闭合）。
    fn strip_simple_quotes(tok: &[u8]) -> &[u8] {
        if tok.len() >= 2 {
            let first = tok[0];
            if (first == b'"' || first == b'\'')
                && tok[tok.len() - 1] == first
                && !tok[1..tok.len() - 1].contains(&first)
            {
                return &tok[1..tok.len() - 1];
            }
        }
        tok
    }

    /// 将单个参数（可含引号片段）去引号拷贝到 `out`；未闭合引号或越界返回 `None`。
    pub fn unquote_single(src: &[u8], out: &mut [u8]) -> Option<usize> {
        let mut quote: Option<u8> = None;
        let mut n = 0usize;
        for &b in src {
            match quote {
                None if b == b'"' || b == b'\'' => quote = Some(b),
                Some(q) if b == q => quote = None,
                _ => {
                    *out.get_mut(n)? = b;
                    n += 1;
                }
            }
        }
        if quote.is_some() {
            return None;
        }
        Some(n)
    }

    /// 按引号感知扫描下一个原始词切片（保留外围引号，用于 `parse_stage` 区分运算符与字面参数）。
    /// 未闭合引号返回 `Err(())`。
    pub fn next_raw_token<'a>(s: &'a [u8], pos: &mut usize) -> Result<Option<&'a [u8]>, ()> {
        while *pos < s.len() && is_ws(s[*pos]) {
            *pos += 1;
        }
        if *pos >= s.len() {
            return Ok(None);
        }
        let start = *pos;
        let mut quote: Option<u8> = None;
        while *pos < s.len() {
            let b = s[*pos];
            match quote {
                None if is_ws(b) => break,
                None if b == b'"' || b == b'\'' => {
                    quote = Some(b);
                    *pos += 1;
                }
                Some(q) if b == q => {
                    quote = None;
                    *pos += 1;
                }
                _ => *pos += 1,
            }
        }
        if quote.is_some() {
            return Err(());
        }
        Ok(Some(&s[start..*pos]))
    }

    /// 按引号感知扫描下一个参数并去除引号定界符写入 `out`（支持空引号 `""` / `''` 返回 `Ok(Some(0))`）。
    /// 未闭合引号或输出缓冲不足返回 `Err(())`。
    pub fn next_unquoted_token(
        s: &[u8],
        pos: &mut usize,
        out: &mut [u8],
    ) -> Result<Option<usize>, ()> {
        while *pos < s.len() && is_ws(s[*pos]) {
            *pos += 1;
        }
        if *pos >= s.len() {
            return Ok(None);
        }
        let mut quote: Option<u8> = None;
        let mut n = 0usize;
        while *pos < s.len() {
            let b = s[*pos];
            match quote {
                None if is_ws(b) => break,
                None if b == b'"' || b == b'\'' => {
                    quote = Some(b);
                    *pos += 1;
                }
                Some(q) if b == q => {
                    quote = None;
                    *pos += 1;
                }
                _ => {
                    if n >= out.len() {
                        return Err(());
                    }
                    out[n] = b;
                    n += 1;
                    *pos += 1;
                }
            }
        }
        if quote.is_some() {
            return Err(());
        }
        Ok(Some(n))
    }

    fn single_help_token<'a>(arg: &'a [u8], buf: &'a mut [u8; 16]) -> Option<&'a [u8]> {
        let mut pos = 0usize;
        let Ok(Some(n)) = next_unquoted_token(arg, &mut pos, buf) else {
            return None;
        };
        if !is_help_opt_bytes(&buf[..n]) {
            return None;
        }
        while pos < arg.len() && is_ws(arg[pos]) {
            pos += 1;
        }
        if pos == arg.len() {
            Some(&buf[..n])
        } else {
            None
        }
    }

    /// 构建 exec argv 字节区（NUL 分隔，支持引号参数与空引号 `""`）写入 `out`。
    /// M6：`pwd` 把 cwd 作为唯一 argv（`-h`/`--help` 除外）；cp/mv 解析两个路径；find 首参 +
    /// `-newer` 后一路径；rm 把 `-r` 原样透传后再解析路径。
    #[inline(never)]
    pub fn encode_exec_argv(cmd: &[u8], arg: &[u8], cwd: &[u8], out: &mut [u8]) -> Option<usize> {
        fn append(out: &mut [u8], cur: usize, tok: &[u8]) -> Option<usize> {
            let end = cur.checked_add(tok.len())?.checked_add(1)?;
            if end > out.len() {
                return None;
            }
            out[cur..cur + tok.len()].copy_from_slice(tok);
            out[cur + tok.len()] = 0;
            Some(end)
        }
        if has_unclosed_quote(arg) {
            return None;
        }
        if cmd == b"pwd" {
            let mut hbuf = [0u8; 16];
            if let Some(help) = single_help_token(arg, &mut hbuf) {
                return append(out, 0, help);
            }
            if cwd.is_empty() {
                return Some(0);
            }
            return append(out, 0, cwd);
        }
        let mut tok_buf = [0u8; crate::line_edit::LINE_CAP];
        let mut argv_len = 0usize;
        if is_path_cmd(cmd) {
            let mut hbuf = [0u8; 16];
            if let Some(help) = single_help_token(arg, &mut hbuf) {
                return append(out, 0, help);
            }
            if cmd == b"write" {
                let mut pos = 0usize;
                let n0 = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()?;
                if let Some(n0) = n0 {
                    let path_tok = &tok_buf[..n0];
                    let mut path = [0u8; SHELL_PATH_MAX];
                    if !path_tok.is_empty() {
                        let n = resolve_path(cwd, path_tok, &mut path);
                        if n > 0 {
                            argv_len = append(out, argv_len, &path[..n])?;
                        }
                    }
                }
                while pos < arg.len() && is_ws(arg[pos]) {
                    pos += 1;
                }
                let rest = &arg[pos..];
                if !rest.is_empty() {
                    if !rest.contains(&b'"') && !rest.contains(&b'\'') {
                        argv_len = append(out, argv_len, rest)?;
                    } else {
                        let mut rpos = 0usize;
                        while let Some(tn) =
                            next_unquoted_token(rest, &mut rpos, &mut tok_buf).ok()?
                        {
                            argv_len = append(out, argv_len, &tok_buf[..tn])?;
                        }
                    }
                }
                return Some(argv_len);
            }
            let mut path_i = 0usize;
            let mut find_newer = false;
            let head_tail = matches!(cmd, b"head" | b"tail");
            let mut options = cmd != b"cat";
            let mut count_value = false;
            let mut pos = 0usize;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                let tok = &tok_buf[..tn];
                if count_value {
                    argv_len = append(out, argv_len, tok)?;
                    count_value = false;
                    continue;
                }
                let is_opt = options && tok.first() == Some(&b'-') && tok.len() > 1;
                let resolve = if cmd == b"find" && find_newer {
                    find_newer = false;
                    true
                } else if is_opt {
                    if (cmd == b"wc" || cmd == b"sort" || head_tail) && tok == b"--" {
                        options = false;
                    }
                    count_value = (head_tail && matches!(tok, b"-n" | b"-c")) || (cmd == b"sort" && tok == b"-j");
                    if cmd == b"find" && tok == b"-newer" {
                        find_newer = true;
                    }
                    false
                } else if cmd == b"cp" || cmd == b"mv" {
                    true
                } else if cmd == b"sort" && tok == b"-" {
                    false
                } else {
                    path_i == 0
                };
                if !is_opt {
                    path_i += 1;
                }
                if resolve {
                    let mut path = [0u8; SHELL_PATH_MAX];
                    let n = if matches!(cmd, b"wc" | b"cat") || head_tail {
                        command_path(cwd, b"", tok, &mut path)?
                    } else {
                        resolve_path(cwd, tok, &mut path)
                    };
                    if n > 0 {
                        argv_len = append(out, argv_len, &path[..n])?;
                    }
                } else {
                    argv_len = append(out, argv_len, tok)?;
                }
            }
            if cmd == b"ls" && path_i == 0 && !cwd.is_empty() {
                argv_len = append(out, argv_len, cwd)?;
            }
            return Some(argv_len);
        }
        if cmd == b"tr" || cmd == b"cut" {
            let mut hbuf = [0u8; 16];
            if let Some(help) = single_help_token(arg, &mut hbuf) {
                return append(out, 0, help);
            }
            let mut count = 0usize;
            let mut scan = 0usize;
            while next_raw_token(arg, &mut scan).ok()?.is_some() {
                count += 1;
            }
            let mut idx = 0usize;
            let mut pos = 0usize;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                let tok = &tok_buf[..tn];
                if count >= 3 && idx + 1 == count && !tok.is_empty() {
                    let mut path = [0u8; SHELL_PATH_MAX];
                    let n = resolve_path(cwd, tok, &mut path);
                    if n > 0 {
                        argv_len = append(out, argv_len, &path[..n])?;
                    } else {
                        argv_len = append(out, argv_len, tok)?;
                    }
                } else {
                    argv_len = append(out, argv_len, tok)?;
                }
                idx += 1;
            }
            return Some(argv_len);
        }
        if cmd == b"dd" {
            let mut pos = 0usize;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                let tok = &tok_buf[..tn];
                let kv = if tok.starts_with(b"if=") {
                    Some((&b"if="[..], &tok[3..]))
                } else if tok.starts_with(b"of=") {
                    Some((&b"of="[..], &tok[3..]))
                } else {
                    None
                };
                if let Some((pref, path_tok)) = kv {
                    if path_tok.is_empty() {
                        argv_len = append(out, argv_len, tok)?;
                    } else {
                        let mut path = [0u8; SHELL_PATH_MAX];
                        let n = resolve_path(cwd, path_tok, &mut path);
                        if n == 0 {
                            argv_len = append(out, argv_len, tok)?;
                        } else {
                            let mut joined = [0u8; SHELL_PATH_MAX + 4];
                            if pref.len() + n > joined.len() {
                                return None;
                            }
                            joined[..pref.len()].copy_from_slice(pref);
                            joined[pref.len()..pref.len() + n].copy_from_slice(&path[..n]);
                            argv_len = append(out, argv_len, &joined[..pref.len() + n])?;
                        }
                    }
                } else {
                    argv_len = append(out, argv_len, tok)?;
                }
            }
            return Some(argv_len);
        }
        if cmd == b"echo" {
            if arg.is_empty() {
                return Some(0);
            }
            if !arg.contains(&b'"') && !arg.contains(&b'\'') {
                if arg == b"-n" {
                    return append(out, 0, b"-n");
                }
                if let Some(after) = arg.strip_prefix(b"-n") {
                    if after.first().is_some_and(|&b| is_ws(b)) {
                        let mut start = 0usize;
                        while start < after.len() && is_ws(after[start]) {
                            start += 1;
                        }
                        argv_len = append(out, 0, b"-n")?;
                        if start < after.len() {
                            argv_len = append(out, argv_len, &after[start..])?;
                        }
                        return Some(argv_len);
                    }
                }
                return append(out, 0, arg);
            }
            let mut pos = 0usize;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                argv_len = append(out, argv_len, &tok_buf[..tn])?;
            }
            return Some(argv_len);
        }
        if cmd == b"test" {
            let mut pos = 0usize;
            let mut first = [0u8; 16];
            let mut second = [0u8; SHELL_PATH_MAX];
            if let Some(n1) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                if n1 <= first.len() && matches!(&tok_buf[..n1], b"-f" | b"-d") {
                    first[..n1].copy_from_slice(&tok_buf[..n1]);
                    if let Some(n2) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                        let has_third = next_raw_token(arg, &mut pos).ok()?.is_some();
                        if !has_third && n2 <= second.len() {
                            second[..n2].copy_from_slice(&tok_buf[..n2]);
                            argv_len = append(out, argv_len, &first[..n1])?;
                            let mut path = [0u8; SHELL_PATH_MAX];
                            let n = resolve_path(cwd, &second[..n2], &mut path);
                            if n > 0 {
                                argv_len = append(out, argv_len, &path[..n])?;
                            } else {
                                argv_len = append(out, argv_len, &second[..n2])?;
                            }
                            return Some(argv_len);
                        }
                    }
                }
            }
            let mut pos = 0usize;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                argv_len = append(out, argv_len, &tok_buf[..tn])?;
            }
            return Some(argv_len);
        }
        if cmd == b"caps" {
            let mut idx = 0usize;
            let mut is_template_load = false;
            let mut pos = 0usize;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                let word = &tok_buf[..tn];
                if idx == 0 && word == b"template" {
                    is_template_load = true;
                } else if idx == 1 && is_template_load {
                    is_template_load = word == b"load";
                } else if idx == 2 && is_template_load {
                    let mut path = [0u8; SHELL_PATH_MAX];
                    let n = resolve_path(cwd, word, &mut path);
                    if n > 0 {
                        argv_len = append(out, argv_len, &path[..n])?;
                    } else {
                        argv_len = append(out, argv_len, word)?;
                    }
                    idx += 1;
                    continue;
                }
                argv_len = append(out, argv_len, word)?;
                idx += 1;
            }
            return Some(argv_len);
        }
        if cmd == b"lore" {
            let mut idx = 0usize;
            let mut sub_buf = [0u8; 32];
            let mut sub_len = 0usize;
            let mut sub2_buf = [0u8; 32];
            let mut sub2_len = 0usize;
            let mut pos = 0usize;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                let word = &tok_buf[..tn];
                if idx == 0 {
                    sub_len = word.len().min(sub_buf.len());
                    sub_buf[..sub_len].copy_from_slice(&word[..sub_len]);
                } else if idx == 1 {
                    sub2_len = word.len().min(sub2_buf.len());
                    sub2_buf[..sub2_len].copy_from_slice(&word[..sub2_len]);
                }
                let sub = &sub_buf[..sub_len];
                let sub2 = &sub2_buf[..sub2_len];
                let is_path_arg = (sub == b"handoff" && idx == 2)
                    || (sub == b"init" && idx == 4)
                    || (sub == b"sync" && matches!(sub2, b"mark" | b"class" | b"import-delta") && idx == 2)
                    || (sub == b"sync" && sub2 == b"export-delta" && idx == 4)
                    || (sub == b"archive" && matches!(sub2, b"export" | b"import") && idx == 2)
                    || (sub == b"shadow" && sub2 == b"mount" && idx == 2)
                    || (sub == b"oci"
                        && !word.starts_with(b"-")
                        && ((sub2 == b"pack-tar" && (idx == 2 || idx == 3))
                            || (sub2 == b"ingest" && idx >= 2)
                            || (matches!(sub2, b"inspect" | b"cat") && idx == 2)));
                if is_path_arg {
                    let mut path = [0u8; SHELL_PATH_MAX];
                    let n = resolve_path(cwd, word, &mut path);
                    if n > 0 {
                        argv_len = append(out, argv_len, &path[..n])?;
                    } else {
                        argv_len = append(out, argv_len, word)?;
                    }
                    idx += 1;
                    continue;
                }
                argv_len = append(out, argv_len, word)?;
                idx += 1;
            }
            return Some(argv_len);
        }
        if cmd == b"curl" {
            let mut pos = 0usize;
            let mut resolve_next = false;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                let word = &tok_buf[..tn];
                if resolve_next {
                    resolve_next = false;
                    let mut path = [0u8; SHELL_PATH_MAX];
                    let n = resolve_path(cwd, word, &mut path);
                    if n > 0 {
                        argv_len = append(out, argv_len, &path[..n])?;
                    } else {
                        argv_len = append(out, argv_len, word)?;
                    }
                } else {
                    if word == b"-o" {
                        resolve_next = true;
                    }
                    argv_len = append(out, argv_len, word)?;
                }
            }
            return Some(argv_len);
        }
        if cmd == b"grep" {
            let mut hbuf = [0u8; 16];
            if let Some(help) = single_help_token(arg, &mut hbuf) {
                return append(out, 0, help);
            }
            let mut pos = 0usize;
            let mut options = true;
            let mut skip_next = false;
            let mut pat_next = false;
            let mut has_pattern = false;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                let word = &tok_buf[..tn];
                if skip_next {
                    skip_next = false;
                    argv_len = append(out, argv_len, word)?;
                    continue;
                }
                if pat_next {
                    pat_next = false;
                    has_pattern = true;
                    argv_len = append(out, argv_len, word)?;
                    continue;
                }
                if options && word.first() == Some(&b'-') && word.len() > 1 {
                    if word == b"--" {
                        options = false;
                    } else if word == b"-j" {
                        skip_next = true;
                    } else if word == b"-e" {
                        pat_next = true;
                    }
                    argv_len = append(out, argv_len, word)?;
                    continue;
                }
                if !has_pattern {
                    has_pattern = true;
                    argv_len = append(out, argv_len, word)?;
                } else if word == b"-" || word.is_empty() {
                    argv_len = append(out, argv_len, word)?;
                } else {
                    let mut path = [0u8; SHELL_PATH_MAX];
                    let n = resolve_path(cwd, word, &mut path);
                    if n > 0 {
                        argv_len = append(out, argv_len, &path[..n])?;
                    } else {
                        argv_len = append(out, argv_len, word)?;
                    }
                }
            }
            return Some(argv_len);
        }
        if matches!(cmd, b"blake3sum" | b"du" | b"lz4") {
            let mut pos = 0usize;
            let mut options = true;
            let mut skip_next = false;
            let mut path_count = 0usize;
            let mut saw_help = false;
            while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
                let word = &tok_buf[..tn];
                if skip_next {
                    skip_next = false;
                    argv_len = append(out, argv_len, word)?;
                    continue;
                }
                if options && word.first() == Some(&b'-') && word.len() > 1 {
                    if word == b"--help" || (cmd != b"du" && word == b"-h") {
                        saw_help = true;
                    }
                    if word == b"--" {
                        options = false;
                    } else if word == b"-j" {
                        skip_next = true;
                    }
                    argv_len = append(out, argv_len, word)?;
                    continue;
                }
                path_count += 1;
                if word == b"-" || word.is_empty() {
                    argv_len = append(out, argv_len, word)?;
                } else {
                    let mut path = [0u8; SHELL_PATH_MAX];
                    let n = resolve_path(cwd, word, &mut path);
                    if n > 0 {
                        argv_len = append(out, argv_len, &path[..n])?;
                    } else {
                        argv_len = append(out, argv_len, word)?;
                    }
                }
            }
            if cmd == b"du" && !saw_help && path_count == 0 && !cwd.is_empty() {
                argv_len = append(out, argv_len, cwd)?;
            }
            return Some(argv_len);
        }
        let mut pos = 0usize;
        while let Some(tn) = next_unquoted_token(arg, &mut pos, &mut tok_buf).ok()? {
            argv_len = append(out, argv_len, &tok_buf[..tn])?;
        }
        Some(argv_len)
    }

    /// find `-name` 子串匹配（非 glob）。空 pat = 全匹配。
    pub fn name_matches(name: &[u8], pat: &[u8]) -> bool {
        if pat.is_empty() {
            return true;
        }
        if name.len() < pat.len() {
            return false;
        }
        name.windows(pat.len()).any(|w| w == pat)
    }

    /// FIND-1：mtime 严格大于才算 newer。任一侧 0（未知）= 否。
    pub fn mtime_is_newer(child: u64, refer: u64) -> bool {
        child > 0 && refer > 0 && child > refer
    }

    /// 小写十六进制（host 可测；blake3sum 打印用）。
    pub fn hex_lower(bytes: &[u8], out: &mut [u8]) -> Option<usize> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let n = bytes.len().checked_mul(2)?;
        if out.len() < n {
            return None;
        }
        for (i, b) in bytes.iter().enumerate() {
            out[i * 2] = HEX[(b >> 4) as usize];
            out[i * 2 + 1] = HEX[(b & 0xf) as usize];
        }
        Some(n)
    }

    /// 逐字节比较：相同 → None；首个差异下标（0 起；较短一方先结束 = 其长度）。
    pub fn cmp_first_diff(a: &[u8], b: &[u8]) -> Option<usize> {
        let n = a.len().min(b.len());
        for i in 0..n {
            if a[i] != b[i] {
                return Some(i);
            }
        }
        if a.len() != b.len() {
            Some(n)
        } else {
            None
        }
    }

    /// 解析 vfs LS 一行：`name` 或 `name/`（目录后缀）。空行 → None。
    pub fn parse_ls_entry(line: &[u8]) -> Option<(&[u8], bool)> {
        if line.is_empty() {
            return None;
        }
        if line.last() == Some(&b'/') {
            let name = &line[..line.len() - 1];
            if name.is_empty() {
                return None;
            }
            Some((name, true))
        } else {
            Some((line, false))
        }
    }

    /// find 递归深度上限。
    pub const FIND_MAX_DEPTH: usize = 8;

    // ---- ENV-1 / PIPE-1（host 可测）----

    /// env / 管道捕获区上限（与 shell 块 ENV_OFF 几何互指）。
    pub const ENV_MAX: usize = shared::startup::ENV_SIZE;
    pub const ENV_MAX_COUNT: usize = 16;
    pub const ENV_OFF: usize = 0x2_0000;
    pub const STDOUT_OFF: usize = 0x2_2000;
    pub const STDOUT_MAX: usize = shared::stdout::CAPACITY;
    pub const PIPE_BUF_OFF: usize = 0x2_4000;
    pub const EXEC_FLAG_CAPTURE: u32 = shared::stdout::CAPTURE;

    /// 打包 env：`|count u32 LE|KEY=VAL\\0 …|`。
    pub fn env_pack(pairs: &[(&[u8], &[u8])], out: &mut [u8]) -> Option<usize> {
        let size = 4 + pairs.iter().map(|(k, v)| k.len() + v.len() + 2).sum::<usize>();
        if pairs.len() > ENV_MAX_COUNT || size > out.len() {
            return None;
        }
        out[..4].copy_from_slice(&(pairs.len() as u32).to_le_bytes());
        let mut cur = 4usize;
        for (k, v) in pairs {
            out[cur..cur + k.len()].copy_from_slice(k);
            cur += k.len();
            out[cur] = b'=';
            cur += 1;
            out[cur..cur + v.len()].copy_from_slice(v);
            cur += v.len();
            out[cur] = 0;
            cur += 1;
        }
        Some(cur)
    }

    pub use shared::startup::env_get;

    /// 写/覆盖一条。返回新打包长度。
    pub fn env_set(packed: &mut [u8], plen: usize, key: &[u8], val: &[u8]) -> Option<usize> {
        let mut pairs: [(&[u8], &[u8]); ENV_MAX_COUNT] = [(&[], &[]); ENV_MAX_COUNT];
        let mut n = 0usize;
        let mut scratch = [0u8; ENV_MAX];
        let used = plen.min(packed.len()).min(ENV_MAX);
        scratch[..used].copy_from_slice(&packed[..used]);
        if used >= 4 {
            let cnt = u32::from_le_bytes([scratch[0], scratch[1], scratch[2], scratch[3]]) as usize;
            let mut i = 4usize;
            for _ in 0..cnt.min(ENV_MAX_COUNT) {
                let start = i;
                while i < used && scratch[i] != 0 {
                    i += 1;
                }
                let ent = &scratch[start..i];
                if i < used {
                    i += 1;
                }
                if let Some(eq) = ent.iter().position(|&c| c == b'=') {
                    if &ent[..eq] != key && n < ENV_MAX_COUNT {
                        pairs[n] = (&ent[..eq], &ent[eq + 1..]);
                        n += 1;
                    }
                }
            }
        }
        if n >= ENV_MAX_COUNT {
            return None;
        }
        pairs[n] = (key, val);
        n += 1;
        env_pack(&pairs[..n], packed)
    }

    /// 删除一条。
    pub fn env_unset(packed: &mut [u8], plen: usize, key: &[u8]) -> Option<usize> {
        let mut pairs: [(&[u8], &[u8]); ENV_MAX_COUNT] = [(&[], &[]); ENV_MAX_COUNT];
        let mut scratch = [0u8; ENV_MAX];
        let used = plen.min(packed.len()).min(ENV_MAX);
        scratch[..used].copy_from_slice(&packed[..used]);
        let mut n = 0usize;
        if used >= 4 {
            let cnt = u32::from_le_bytes([scratch[0], scratch[1], scratch[2], scratch[3]]) as usize;
            let mut i = 4usize;
            for _ in 0..cnt.min(ENV_MAX_COUNT) {
                let start = i;
                while i < used && scratch[i] != 0 {
                    i += 1;
                }
                let ent = &scratch[start..i];
                if i < used {
                    i += 1;
                }
                if let Some(eq) = ent.iter().position(|&c| c == b'=') {
                    if &ent[..eq] != key && n < ENV_MAX_COUNT {
                        pairs[n] = (&ent[..eq], &ent[eq + 1..]);
                        n += 1;
                    }
                }
            }
        }
        env_pack(&pairs[..n], packed)
    }

    /// PATH 下一分量。`start` = 上次返回的 next。
    pub fn path_next(path: &[u8], start: usize) -> (Option<&[u8]>, usize) {
        if start >= path.len() {
            return (None, start);
        }
        let mut i = start;
        while i < path.len() && path[i] == b':' {
            i += 1;
        }
        if i >= path.len() {
            return (None, i);
        }
        let s = i;
        while i < path.len() && path[i] != b':' {
            i += 1;
        }
        (Some(&path[s..i]), i)
    }

    /// 生成供 STAT 和 EXEC 共用的规范化绝对路径。dir 为空表示显式路径；超出 `out` 容量返回 `None`。
    pub fn command_path(cwd: &[u8], dir: &[u8], cmd: &[u8], out: &mut [u8]) -> Option<usize> {
        let parts: [&[u8]; 3] = if cmd.starts_with(b"/") {
            [b"", b"", cmd]
        } else if dir.starts_with(b"/") {
            [b"", dir, cmd]
        } else {
            [cwd, dir, cmd]
        };
        let absolute = parts.iter().any(|p| p.starts_with(b"/"));
        let mut segs: [&[u8]; PATH_SEG_MAX] = [&[]; PATH_SEG_MAX];
        let mut depth = 0usize;
        for part in parts {
            if !push_path_segments(part, &mut segs, &mut depth) {
                return None;
            }
        }
        if depth == 0 {
            if absolute {
                *out.get_mut(0)? = b'/';
                return Some(1);
            }
            return Some(0);
        }
        let mut len = 0usize;
        for (idx, seg) in segs[..depth].iter().enumerate() {
            if absolute || idx > 0 {
                *out.get_mut(len)? = b'/';
                len += 1;
            }
            out.get_mut(len..len + seg.len())?.copy_from_slice(seg);
            len += seg.len();
        }
        Some(len)
    }

    fn format_u32_dec(mut v: u32, buf: &mut [u8; 10]) -> &[u8] {
        let mut idx = buf.len();
        loop {
            idx -= 1;
            buf[idx] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        &buf[idx..]
    }

    /// `$VAR` / `${VAR}` 展开。未知变量 → 空。
    pub fn expand_vars(src: &[u8], packed: &[u8], out: &mut [u8]) -> Option<usize> {
        expand_line(src, packed, &[], 0, out)
    }

    /// 展开环境变量和当前脚本的 `$1` 到 `$9`（单引号 `'...'` 内按字面保留，双引号 `"..."` 内正常展开）。
    pub fn expand_vars_with_args(
        src: &[u8],
        packed: &[u8],
        args: &[u8],
        out: &mut [u8],
    ) -> Option<usize> {
        expand_line(src, packed, args, 0, out)
    }

    /// 统一引号感知变量展开：支持 `$?` / `${?}`（最近退出状态码）、`$1`..`$9` / `${1}`..`${9}`、
    /// `$NAME` / `${NAME}`（`[A-Za-z_][A-Za-z0-9_]*`）；单引号 `'...'` 内严格按字面保留，
    /// 孤立 `$`（后跟空白/行尾/非标识字符）按字面 `$` 保留。
    pub fn expand_line(
        src: &[u8],
        packed: &[u8],
        args: &[u8],
        last_status: u32,
        out: &mut [u8],
    ) -> Option<usize> {
        let mut i = 0usize;
        let mut o = 0usize;
        let mut quote: Option<u8> = None;
        let mut pos_buf = [0u8; crate::line_edit::LINE_CAP];
        let mut status_buf = [0u8; 10];
        while i < src.len() {
            let b = src[i];
            match quote {
                None if b == b'"' || b == b'\'' => {
                    quote = Some(b);
                    if o >= out.len() {
                        return None;
                    }
                    out[o] = b;
                    o += 1;
                    i += 1;
                    continue;
                }
                Some(q) if b == q => {
                    quote = None;
                    if o >= out.len() {
                        return None;
                    }
                    out[o] = b;
                    o += 1;
                    i += 1;
                    continue;
                }
                _ => {}
            }
            if b == b'$' && i + 1 < src.len() && quote != Some(b'\'') {
                let next_ch = src[i + 1];
                let parsed = if next_ch == b'?' {
                    Some((&b"?"[..], i + 2))
                } else if next_ch == b'{' {
                    let mut j = i + 2;
                    while j < src.len() && src[j] != b'}' {
                        j += 1;
                    }
                    if j >= src.len() || j == i + 2 {
                        return None;
                    }
                    Some((&src[i + 2..j], j + 1))
                } else if matches!(next_ch, b'1'..=b'9') {
                    Some((&src[i + 1..i + 2], i + 2))
                } else if next_ch == b'_' || next_ch.is_ascii_alphabetic() {
                    let mut j = i + 2;
                    while j < src.len() && (src[j] == b'_' || src[j].is_ascii_alphanumeric()) {
                        j += 1;
                    }
                    Some((&src[i + 1..j], j))
                } else {
                    None
                };
                if let Some((name, next)) = parsed {
                    let value: Option<&[u8]> = match name {
                        b"?" => Some(format_u32_dec(last_status, &mut status_buf)),
                        [pos @ b'1'..=b'9'] => {
                            let target = (pos - b'1') as usize;
                            let mut cur = 0usize;
                            let mut idx = 0usize;
                            let mut found = None;
                            while let Ok(Some(n)) =
                                next_unquoted_token(args, &mut cur, &mut pos_buf)
                            {
                                if idx == target {
                                    found = Some(&pos_buf[..n]);
                                    break;
                                }
                                idx += 1;
                            }
                            found
                        }
                        _ => env_get(packed, name),
                    };
                    if let Some(val) = value {
                        if o + val.len() > out.len() {
                            return None;
                        }
                        out[o..o + val.len()].copy_from_slice(val);
                        o += val.len();
                    }
                    i = next;
                    continue;
                }
            }
            if o >= out.len() {
                return None;
            }
            out[o] = b;
            o += 1;
            i += 1;
        }
        Some(o)
    }

    /// 一行里的 I/O 重定向（整行一份；管道段各自 strip）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct IoRedir<'a> {
        pub stdout: Option<&'a [u8]>,
        pub append: bool,
        pub stdin: Option<&'a [u8]>,
    }

    pub struct CommandStage<'line, 'args> {
        pub cmd: &'line [u8],
        pub args: &'args [u8],
        pub io: IoRedir<'line>,
    }

    /// 引号感知扫描单个阶段词，支持独立或紧贴词面的 `<` / `>` / `>>` 运算符。
    fn next_stage_token<'a>(s: &'a [u8], pos: &mut usize) -> Result<Option<&'a [u8]>, ()> {
        while *pos < s.len() && is_ws(s[*pos]) {
            *pos += 1;
        }
        if *pos >= s.len() {
            return Ok(None);
        }
        let start = *pos;
        if s[start] == b'<' {
            *pos += 1;
            return Ok(Some(&s[start..*pos]));
        }
        if s[start] == b'>' {
            *pos += if start + 1 < s.len() && s[start + 1] == b'>' {
                2
            } else {
                1
            };
            return Ok(Some(&s[start..*pos]));
        }
        let mut quote: Option<u8> = None;
        while *pos < s.len() {
            let b = s[*pos];
            match quote {
                None if is_ws(b) || b == b'<' || b == b'>' => break,
                None if b == b'"' || b == b'\'' => {
                    quote = Some(b);
                    *pos += 1;
                }
                Some(q) if b == q => {
                    quote = None;
                    *pos += 1;
                }
                _ => *pos += 1,
            }
        }
        if quote.is_some() {
            return Err(());
        }
        Ok(Some(&s[start..*pos]))
    }

    /// 拆出阶段命令与重定向（引号感知：引号内的空格/运算符按字面参数保留），按原顺序把全部普通参数写入 out。
    pub fn parse_stage<'line, 'args>(
        stage: &'line [u8], out: &'args mut [u8],
    ) -> Option<CommandStage<'line, 'args>> {
        let mut pos = 0usize;
        let mut cmd = None;
        let mut io = IoRedir::default();
        let mut n = 0;
        while let Some(word) = next_stage_token(stage, &mut pos).ok()? {
            if matches!(word, b"<" | b">" | b">>") {
                let raw_path = next_stage_token(stage, &mut pos)
                    .ok()?
                    .filter(|&w| !matches!(w, b"<" | b">" | b">>"))?;
                let path = strip_simple_quotes(raw_path);
                if path.is_empty() {
                    return None;
                }
                if word == b"<" {
                    io.stdin = Some(path);
                } else {
                    io.stdout = Some(path);
                    io.append = word == b">>";
                }
            } else if cmd.is_none() {
                let c = strip_simple_quotes(word);
                if c.is_empty() {
                    return None;
                }
                cmd = Some(c);
            } else {
                if n != 0 {
                    *out.get_mut(n)? = b' ';
                    n += 1;
                }
                out.get_mut(n..n + word.len())?.copy_from_slice(word);
                n += word.len();
            }
        }
        Some(CommandStage { cmd: cmd?, args: &out[..n], io })
    }

    /// 空格拼接 token（给 encode_exec_argv 当 arg）。
    pub fn join_tokens(toks: &[&[u8]], out: &mut [u8]) -> Option<usize> {
        let mut o = 0usize;
        for (i, t) in toks.iter().enumerate() {
            if i > 0 {
                if o >= out.len() {
                    return None;
                }
                out[o] = b' ';
                o += 1;
            }
            if o + t.len() > out.len() {
                return None;
            }
            out[o..o + t.len()].copy_from_slice(t);
            o += t.len();
        }
        Some(o)
    }

    pub const PIPELINE_MAX: usize = 4;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Condition {
        Always,
        Success,
        Failure,
    }

    impl Condition {
        pub fn matches(self, status: u32) -> bool {
            match self {
                Self::Always => true,
                Self::Success => status == 0,
                Self::Failure => status != 0,
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ChainOp {
        And,
        Or,
        Seq,
    }

    fn find_cond_op(s: &[u8]) -> Option<(usize, ChainOp, usize)> {
        let mut quote: Option<u8> = None;
        let mut i = 0usize;
        while i < s.len() {
            let b = s[i];
            match quote {
                None if b == b'"' || b == b'\'' => quote = Some(b),
                Some(q) if b == q => quote = None,
                None if b == b';' => return Some((i, ChainOp::Seq, 1)),
                None if i + 1 < s.len() && b == b'&' && s[i + 1] == b'&' => {
                    return Some((i, ChainOp::And, 2));
                }
                None if i + 1 < s.len() && b == b'|' && s[i + 1] == b'|' => {
                    return Some((i, ChainOp::Or, 2));
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// 按 POSIX 引号感知规则剥离行首、空白或分号后的 `#` 注释（保留引号内 `"#..."` / `'#...'`、`$#` 与词中 `foo#bar`）。
    pub fn strip_shell_comment(line: &[u8]) -> &[u8] {
        let mut quote: Option<u8> = None;
        let mut i = 0usize;
        while i < line.len() {
            let b = line[i];
            match quote {
                None if b == b'"' || b == b'\'' => quote = Some(b),
                Some(q) if b == q => quote = None,
                None if b == b'#' && (i == 0 || is_ws(line[i - 1]) || line[i - 1] == b';') => {
                    return &line[..i];
                }
                _ => {}
            }
            i += 1;
        }
        line
    }

    /// 先剥离 `#` 注释并检查整行引号闭合性，每次迭代返回尚未展开变量的一个管道及其执行条件（支持 `;`、`&&`、`||`）。
    pub fn conditional_chain(line: &[u8]) -> Option<impl Iterator<Item = (Condition, &[u8])>> {
        let line = strip_shell_comment(line);
        if has_unclosed_quote(line) {
            return None;
        }
        let line = line.trim_ascii();
        let mut remaining = (!line.is_empty()).then_some(line);
        let mut condition = Condition::Always;
        let chain = core::iter::from_fn(move || {
            let rest = remaining.take()?;
            let current = condition;
            let pipeline = if let Some((end, op, op_len)) = find_cond_op(rest) {
                let after = &rest[end + op_len..];
                match op {
                    ChainOp::And => {
                        condition = Condition::Success;
                        remaining = Some(after);
                    }
                    ChainOp::Or => {
                        condition = Condition::Failure;
                        remaining = Some(after);
                    }
                    ChainOp::Seq => {
                        condition = Condition::Always;
                        let after_trimmed = after.trim_ascii();
                        remaining = (!after_trimmed.is_empty()).then_some(after);
                    }
                }
                &rest[..end]
            } else {
                rest
            };
            Some((current, pipeline))
        });
        let mut stages = [&[][..]; PIPELINE_MAX];
        if chain.clone().any(|(condition, pipeline)| {
            (condition == Condition::Success && pipeline.starts_with(b"&"))
                || split_pipes(pipeline, &mut stages) == 0
        }) {
            return None;
        }
        Some(chain.map(|(condition, pipeline)| (condition, pipeline.trim_ascii())))
    }

    /// 按引号外 `|` 切分单个管道。遇到未闭合引号、空段或装不下的管道时返回 0。
    pub fn split_pipes<'a>(line: &'a [u8], out: &mut [&'a [u8]]) -> usize {
        if has_unclosed_quote(line) {
            return 0;
        }
        let cap = out.len().min(PIPELINE_MAX);
        let mut n = 0usize;
        let mut start = 0usize;
        let mut quote: Option<u8> = None;
        for (i, &b) in line.iter().enumerate() {
            match quote {
                None if b == b'"' || b == b'\'' => quote = Some(b),
                Some(q) if b == q => quote = None,
                None if b == b'|' => {
                    let stage = line[start..i].trim_ascii();
                    if stage.is_empty() || n >= cap {
                        return 0;
                    }
                    out[n] = stage;
                    n += 1;
                    start = i + 1;
                }
                _ => {}
            }
        }
        let tail = line[start..].trim_ascii();
        if tail.is_empty() || n >= cap {
            return 0;
        }
        out[n] = tail;
        n + 1
    }
}

/// Task M2（D52）：命令 app 公共 panic handler（每 bin 以本宏声明——
/// 与 M1 echo 的 handler 同构：打印 bin 标签 + 位置后 spin，可经
/// watchdog 观察；禁止吞没）。
#[macro_export]
macro_rules! app_panic_handler {
    ($label:expr) => {
        #[cfg(target_arch = "riscv64")]
        #[panic_handler]
        fn panic(info: &core::panic::PanicInfo) -> ! {
            use sos_services::console::{putdec, putstr};
            putstr("[sos-services] ");
            putstr($label);
            putstr(" PANIC: ");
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
    };
}

/// Task M2（D52）：/bin 命令 app 公共运行库（仅 riscv64）。
///
/// 运行形态（D52 第三层 ABI）：pm 的 handle_exec 经 vfs READ 把 /bin/<cmd>
/// 镜像物化到 MM 池块（镜像块，RWX，链接 VA 0x40000000——argv 块在
/// ARGV_OFF）+ 分配独立 W 块（2MiB，map_block 进 app 根 VA 0x40400000）
/// 后 process_create + GO（EXEC_GO_MAGIC + [4..12]=W 块 HPA u64 LE）。
/// 全部可写命令状态（send/recv 缓冲、W HPA 缓存）在镜像块 .bss；W 块
/// **仅作数据面**：vfs 客户端区块（path @ PATH_OFF、内容 @ DATA_OFF）、
/// blk 缓冲（offset 0x10000）、run 的 argv 转发区（offset SHELL_ARGV_OFF）
/// ——W 块可被 pm 收回复用（/bin/run → CMD_RUN 的 app 区块交接），app
/// 收到 CMD_RUN 回复后不得再触碰 W 块。
#[cfg(target_arch = "riscv64")]
pub mod client {
    use core::cell::UnsafeCell;
    use shared::{Error, Message};
    use sos_services::bin_protocol::{APP_W_VA, EXEC_GO_MAGIC};
    use sos_services::blk_protocol::{BLK_PID, NAME_BLK};
    use sos_services::cap_protocol::CMD_CAP_QUERY;
    use sos_services::console::{putdec, putstr};
    use sos_services::endpoint::{BlockLease, EndpointHandle};
    use sos_services::net_protocol::NAME_NET;
    use sos_services::pm_protocol::PM_PID;
    use sos_services::reg_protocol::NAME_PM;
    use sos_services::syscall;
    use sos_services::vfs_protocol::{DATA_OFF, NAME_VFS, PATH_OFF, VFS_PID};
    pub use super::cmd::vfs_err_name;

    /// W 块 VA 基址（pm 经 map_block 映射；GO 到达前不可访问）。
    pub const W_VA: usize = APP_W_VA;
    /// vfs 客户端区块 path 区 VA（W 块内 offset PATH_OFF）。
    pub const PATH_VA: usize = W_VA + PATH_OFF;
    /// vfs 客户端区块内容/ls 结果区 VA（W 块内 offset DATA_OFF）。
    pub const DATA_VA: usize = W_VA + DATA_OFF;
    /// blk 数据缓冲 VA（W 块内 offset 0x10000——J4 BLK_BUF_OFF 同款几何）。
    pub const BLK_BUF_VA: usize = W_VA + 0x1_0000;
    /// run 的 argv 转发区 VA（W 块内 offset SHELL_ARGV_OFF 0x1C000——
    /// 与 shell 的 argv 区同款布局：NUL 分隔字节）。
    pub const FWD_ARGV_VA: usize = W_VA + 0x1_C000;

    // 消息缓冲与 W HPA 缓存（.bss static——镜像块 RWX；W 块仅作数据面，
    // 见模块头）。
    struct SendBuf(UnsafeCell<Message>);
    /// SAFETY：单 hart 顺序执行（VU 进程无并发路径）。
    unsafe impl Sync for SendBuf {}
    static SEND: SendBuf = SendBuf(UnsafeCell::new(Message::new()));

    struct RecvBuf(UnsafeCell<Message>);
    /// SAFETY：同 SendBuf。
    unsafe impl Sync for RecvBuf {}
    static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

    struct WStore(UnsafeCell<usize>);
    /// SAFETY：同 SendBuf。
    unsafe impl Sync for WStore {}
    static W_HPA: WStore = WStore(UnsafeCell::new(0));

    struct CapStore(UnsafeCell<usize>);
    unsafe impl Sync for CapStore {}
    static CAP_BASE: CapStore = CapStore(UnsafeCell::new(0));

    struct RegSlotCell(UnsafeCell<Option<usize>>);
    unsafe impl Sync for RegSlotCell {}
    static REG_SLOT: RegSlotCell = RegSlotCell(UnsafeCell::new(None));

    struct EndpointCache(UnsafeCell<[EndpointHandle; 4]>);
    unsafe impl Sync for EndpointCache {}
    /// ADR-T4：经 `service-ipc-reg` 按服务标签委托绑定的代际 `EndpointHandle` 缓存
    /// `[0]=NAME_PM, [1]=NAME_VFS, [2]=NAME_BLK, [3]=NAME_NET`（监督重启后自动检测 `InvalidPid` 并重绑）。
    static SVC_ENDPOINTS: EndpointCache = EndpointCache(UnsafeCell::new([
        EndpointHandle::unbound(NAME_PM),
        EndpointHandle::unbound(NAME_VFS),
        EndpointHandle::unbound(NAME_BLK),
        EndpointHandle::unbound(NAME_NET),
    ]));

    fn init_service_handles() {
        unsafe {
            let eps = &mut *SVC_ENDPOINTS.0.get();
            for ep in eps.iter_mut() {
                ep.reset();
            }
        }
    }

    #[inline]
    pub fn send_to_service_ep(idx: usize, fallback_pid: usize, msg: &Message) -> Result<usize, Error> {
        let reg_slot = unsafe { &mut *REG_SLOT.0.get() };
        let ep = unsafe { &mut (&mut *SVC_ENDPOINTS.0.get())[idx] };
        match ep.send_with_rebind(reg_slot, msg) {
            Ok(pid) => Ok(pid),
            Err(Error::NotFound) if fallback_pid != 0 => {
                let err = syscall::ipc_send(fallback_pid, msg);
                if err == Error::Success {
                    Ok(fallback_pid)
                } else {
                    Err(err)
                }
            }
            Err(e) => Err(e),
        }
    }

    #[inline]
    pub fn send_to_service(idx: usize, fallback_pid: usize, msg: &Message) -> Error {
        match send_to_service_ep(idx, fallback_pid, msg) {
            Ok(_) => Error::Success,
            Err(e) => e,
        }
    }

    #[inline]
    pub fn send_to_net(msg: &Message) -> Result<usize, Error> {
        send_to_service_ep(3, 0, msg)
    }

    #[inline]
    pub fn send_msg_mut() -> &'static mut Message {
        // SAFETY：单 hart 顺序执行；本进程唯一使用者。
        unsafe { &mut *SEND.0.get() }
    }

    #[inline]
    pub fn recv_msg_mut() -> &'static mut Message {
        // SAFETY：同 send_msg_mut。
        unsafe { &mut *RECV.0.get() }
    }

    /// 本进程 W 块 HPA（GO 或 `CMD_SHELL_INIT` 时缓存）。
    #[inline]
    pub fn w_hpa() -> usize {
        // SAFETY：单 hart 顺序执行。
        unsafe { *W_HPA.0.get() }
    }

    /// 由 `/bin/shell` 在 `CMD_SHELL_INIT` 握手后写入会话专属 2MiB 工作块 HPA 并预热服务句柄。
    #[inline]
    pub fn set_w_hpa(hpa: usize) {
        unsafe { *W_HPA.0.get() = hpa };
        init_service_handles();
    }

    /// 等 pm 的 GO（EXEC_GO_MAGIC + [4..12]=W 块 HPA u64 LE +
    /// [12..16]=flags）。bit0 = stdout 捕获（W 已映射 `APP_W_VA`）。
    pub fn receive_go() -> usize {
        loop {
            let msg = recv_msg_mut();
            let err = syscall::ipc_recv(msg);
            let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
            if err == Error::Success && magic == EXEC_GO_MAGIC {
                let hpa = (vu32(msg, 4) as u64) | ((vu32(msg, 8) as u64) << 32);
                let flags = vu32(msg, 12);
                // SAFETY：单 hart 顺序执行。
                unsafe { *W_HPA.0.get() = hpa as usize };
                if flags & super::cmd::EXEC_FLAG_CAPTURE != 0 && hpa != 0 {
                    unsafe {
                        *CAP_BASE.0.get() = W_VA + super::cmd::STDOUT_OFF;
                    }
                }
                return hpa as usize;
            }
        }
    }

    /// 普通应用收到 GO 后，为已有的服务客户端初始化句柄缓存。
    pub fn wait_go() -> usize {
        let hpa = receive_go();
        init_service_handles();
        hpa
    }

    /// PIPE-1：用户输出。捕获开启时写入 W 块 stdout 区，否则 UART。
    pub fn out_str(s: &str) {
        let base = unsafe { *CAP_BASE.0.get() };
        if base == 0 {
            putstr(s);
            return;
        }
        for b in s.bytes() {
            out_byte(base, b);
        }
    }

    pub fn out_dec(n: usize) {
        let base = unsafe { *CAP_BASE.0.get() };
        if base == 0 {
            putdec(n);
            return;
        }
        if n == 0 {
            out_byte(base, b'0');
            return;
        }
        let mut buf = [0u8; 20];
        let mut i = buf.len();
        let mut v = n;
        while v > 0 {
            i -= 1;
            buf[i] = b'0' + (v % 10) as u8;
            v /= 10;
        }
        for b in &buf[i..] {
            out_byte(base, *b);
        }
    }

    fn out_byte(base: usize, b: u8) {
        // SAFETY：W 块已映射；头 = flag u32 + shared::stdout::Output { len, truncated, bytes }。
        unsafe {
            (&mut *((base + 4) as *mut shared::stdout::Output)).append(&[b]);
        }
    }

    /// 单字节用户输出（捕获或 UART）。
    pub fn out_raw(b: u8) {
        let base = unsafe { *CAP_BASE.0.get() };
        if base == 0 {
            let _ = sos_services::syscall::putchar(b);
        } else {
            out_byte(base, b);
        }
    }

    /// Message.payload 的 4 字节对齐 offset 读 u32（volatile 强制真实加载
    /// ——O2 跨 ecall 陈旧寄存器误调度纪律，Task I payload_u32 先例）。
    #[inline]
    pub fn vu32(msg: &Message, off: usize) -> u32 {
        // SAFETY：off 4 对齐；Message 布局见 shared/ 契约。
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
    }

    /// Message.payload 的 4 字节对齐 offset 读 u64（两个 volatile u32
    /// 组合，避免 8 字节对齐假设；理由见 [`vu32`]）。
    #[inline]
    pub fn vu64(msg: &Message, off: usize) -> u64 {
        (vu32(msg, off) as u64) | ((vu32(msg, off + 4) as u64) << 32)
    }

    /// 等指定 sender + 命令回显的回复（非匹配忽略；volatile 逐字段拷贝
    /// ——与 service_shell wait_reply 同款纪律，FS-1 实测修复）。
    pub fn wait_reply(sender: usize, cmd: u8) -> Message {
        loop {
            let rmsg = recv_msg_mut();
            let err = syscall::ipc_recv(rmsg);
            // volatile：内核在 ecall 期间写入。
            let s = unsafe { core::ptr::read_volatile(&rmsg.sender as *const u32) };
            let c = unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr()) };
            if err == Error::Success && s as usize == sender && c == cmd {
                let mut out = Message::new();
                out.sender = s;
                out.recver = unsafe { core::ptr::read_volatile(&rmsg.recver as *const u32) };
                for i in 0..32 {
                    out.payload[i] =
                        unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr().add(i)) };
                }
                return out;
            }
        }
    }

    /// path 字节 → W 块 PATH_VA（volatile——跨 ecall 共享面纪律）。
    pub fn put_path(path: &str) {
        for (i, b) in path.bytes().enumerate() {
            // SAFETY：PATH_VA + i 在 W 块内（path ≤ 128，vfs 同值）。
            unsafe { core::ptr::write_volatile((PATH_VA + i) as *mut u8, b) };
        }
    }

    /// 内容字节 → W 块 DATA_VA（volatile；vfs 经 MM map 数据面读取）。
    pub fn put_data(bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            // SAFETY：DATA_VA + i 在 W 块内（内容 ≤ FS_CONTENT_MAX）。
            unsafe { core::ptr::write_volatile((DATA_VA + i) as *mut u8, *b) };
        }
    }

    /// 从 DATA_VA 读回 n 字节并打印（cat/ls 结果输出；内容为 ASCII）。
    pub fn print_data(n: usize) {
        let cap = n.min(1024);
        for i in 0..cap {
            let b = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
            syscall::putchar(b);
        }
    }

    /// vfs 单次请求（cmd + path + data_len；path → PATH_VA）→ 等回复。
    /// 返回 (err, val0, val1)。W HPA = 客户端区块参数（GO 携带）。
    /// offset 默认 0（`Message::new` 清零 + 本封装）——CMD_READ 仍为整文件。
    pub fn vfs_io(cmd: u8, path: &str, data_len: u32) -> (u32, u64, u64) {
        vfs_io_at(cmd, path, 0, data_len)
    }

    /// vfs 单次请求（cmd + path + offset + len）。CMD_READ / CMD_WRITE
    /// 语义见 `vfs_protocol`（WRITE offset=0 = 覆盖；`WRITE_APPEND` = 追加）。
    /// STAT：`(err, kind, size, mtime)`。mtime = 回复 `[24..32]`（CLOCK-1）。
    pub fn vfs_stat(path: &str) -> (u32, u64, u64, u64) {
        put_path(path);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = sos_services::vfs_protocol::CMD_STAT;
        msg.payload[4..12].copy_from_slice(&BlockLease::WIRE_GPA_CALLER_LEASE.to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
        msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
        msg.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
        let Ok(target_pid) = send_to_service_ep(1, VFS_PID, msg) else {
            return (0xFFFF_FFFF, 0, 0, 0);
        };
        let reply = wait_reply(target_pid, sos_services::vfs_protocol::CMD_STAT);
        (
            vu32(&reply, 4),
            vu64(&reply, 8),
            vu64(&reply, 16),
            vu64(&reply, 24),
        )
    }

    pub fn vfs_io_at(cmd: u8, path: &str, offset: u32, len: u32) -> (u32, u64, u64) {
        put_path(path);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = cmd;
        msg.payload[4..12].copy_from_slice(&BlockLease::WIRE_GPA_CALLER_LEASE.to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
        msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
        msg.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
        msg.payload[24..28].copy_from_slice(&len.to_le_bytes());
        msg.payload[28..32].copy_from_slice(&offset.to_le_bytes());
        let target_pid = match send_to_service_ep(1, VFS_PID, msg) {
            Ok(pid) => pid,
            Err(serr) => {
                putstr("[sos-services] apps: vfs send failed err ");
                putdec(serr as usize);
                putstr("\n");
                return (0xFFFF_FFFF, 0, 0);
            }
        };
        let reply = wait_reply(target_pid, cmd);
        (vu32(&reply, 4), vu64(&reply, 8), vu64(&reply, 16))
    }

    /// pm cap_query 单次（返回 `(是否持权, PM 解析后的真实目标 PID)`；支持 `CAP_TARGET_CALLER_SHELL`）。
    pub fn pm_cap_query_target(target: usize, cap: u32) -> (bool, usize) {
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_CAP_QUERY;
        msg.payload[4..12].copy_from_slice(&(target as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&cap.to_le_bytes());
        let serr = send_to_service(0, PM_PID, msg);
        if serr != Error::Success {
            putstr("[sos-services] apps: cap query send failed err ");
            putdec(serr as usize);
            putstr("\n");
            return (false, target);
        }
        let reply = wait_reply(PM_PID, CMD_CAP_QUERY);
        let resolved = vu32(&reply, 20) as usize;
        (
            vu32(&reply, 4) == Error::Success as u32,
            if resolved != 0 { resolved } else { target },
        )
    }

    /// pm cap_query 单次（Success = 快照含权或授权有效；其余 → 不含权）。
    pub fn pm_cap_query(target: usize, cap: u32) -> bool {
        pm_cap_query_target(target, cap).0
    }

    /// blk read/write 请求（运行时 hpa/offset 参数）→ 回复 err。
    /// 数据面 = W 块内 BLK_BUF_VA（共享块，禁止 IPC 消息流冒充）。
    pub fn blk_io(cmd: u8, block_no: u64, hpa: usize, offset: u32) -> u32 {
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = cmd;
        msg.payload[4..12].copy_from_slice(&block_no.to_le_bytes());
        msg.payload[12..20].copy_from_slice(&(hpa as u64).to_le_bytes());
        msg.payload[20..24].copy_from_slice(&offset.to_le_bytes());
        let serr = send_to_service(2, BLK_PID, msg);
        if serr != Error::Success {
            putstr("[sos-services] apps: blk io send failed err ");
            putdec(serr as usize);
            putstr("\n");
            return 2; // blk ERR_INVALID_ARG
        }
        let reply = wait_reply(BLK_PID, cmd);
        vu32(&reply, 4)
    }

    /// 向 service-mm 申请 2MiB 临时数据面区块并映射至 `va`（2MiB 对齐）。
    pub fn alloc_block(va: usize) -> Option<usize> {
        use sos_services::mm_protocol::CMD_ALLOC;
        use sos_services::pm_protocol::MM_PID;

        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_ALLOC;
        msg.payload[8..16].copy_from_slice(&(va as u64).to_le_bytes());
        if syscall::ipc_send(MM_PID, msg) != Error::Success {
            return None;
        }
        let reply = wait_reply(MM_PID, CMD_ALLOC);
        if vu32(&reply, 4) != 0 {
            return None;
        }
        let hpa = vu64(&reply, 16) as usize;
        (hpa != 0).then_some(hpa)
    }

    /// 释放本进程经 [`alloc_block`] 申请的 2MiB 区块（`hpa == 0` 为无操作）。
    pub fn free_block(hpa: usize) {
        use sos_services::mm_protocol::CMD_FREE;
        use sos_services::pm_protocol::MM_PID;

        if hpa == 0 {
            return;
        }
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_FREE;
        msg.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
        if syscall::ipc_send(MM_PID, msg) == Error::Success {
            let _ = wait_reply(MM_PID, CMD_FREE);
        }
    }

    /// 经防 ABA 能力句柄探测目标进程同代存活（`handle_send(slot, null)` 不入队空消息，且防 PID 复用误判）。
    /// 前几次采用无休眠让出以保证短命令零延迟返回，其后转入低功耗 `yield_wait`（子进程退出时内核立即唤醒）。
    pub fn probe_exit(pid: usize) {
        let (err, slot) = syscall::handle_mint(pid, shared::HANDLE_RIGHT_SEND);
        if err != Error::Success {
            return;
        }
        let mut fast_polls = 0u32;
        loop {
            let perr = syscall::handle_send(slot, core::ptr::null());
            if perr == Error::InvalidPid {
                let _ = syscall::handle_drop(slot);
                return;
            }
            if fast_polls < 8 {
                fast_polls += 1;
                syscall::yield_now();
            } else {
                syscall::yield_wait(200_000);
            }
        }
    }
}
