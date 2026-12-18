//! `sos-services` —— ScriptOS 用户态系统服务支持库与公共协议定义。
//!
//! 本 crate 下的系统服务均为 **VU 用户态进程**：每进程独立 Sv39 根页表、
//! 统一链接 VA `0x4000_0000`。所有特权操作经 `shared/` 契约的 VU `ecall`
//! 进入 `sos-kernel`，本 crate 不含任何内核态代码。

#![no_std]

/// 用户态静默开关：纯净交互模式下抑制常规 IPC 协议步骤日志，仅打印错误与诊断。
#[inline]
pub const fn quiet() -> bool {
    true
}

/// 纯净交互输出开关：抑制内部调试证据行，仅向串口打印用户可见内容与真实错误。
#[inline]
pub const fn clean() -> bool {
    true
}

#[cfg(test)]
#[path = "bin/store/history.rs"]
mod store_history;
pub mod action_view;
pub mod ansi_fb;
pub mod aslr;
pub mod cap_policy;
pub mod chan_frame;
pub mod cordis;
pub mod elf;
pub mod endpoint;
pub mod grant;
pub mod mm_tier;
pub mod package_image;
#[cfg(test)]
#[path = "bin/vfs/spaces.rs"]
mod package_spaces;
pub mod pm_caps;
pub mod schema;
pub mod service_image;
pub mod sync;
pub mod system_image;
pub mod wasm;
pub mod wasm_wasi;
pub mod ws_env;
#[cfg(target_arch = "riscv64")]
pub mod app_vfs;

/// service-pm 请求/回复基础协议。
pub mod protocol {
    /// 命令 1：创建进程。参数：payload[4..8]=镜像大小 u32 LE、
    /// payload[8..16]=镜像 GPA u64 LE、payload[16..24]=目标 VA u64 LE。
    pub const CMD_CREATE: u8 = 1;
    /// 命令 3：退出请求。服务/应用请求退出 → pm 执行注销、依赖撤出与区块回收后回复批准。
    pub const CMD_EXIT_REQUEST: u8 = 3;
}

/// service-pm 退出协调与固定服务 PID 约定。
pub mod pm_protocol {
    /// pm → 依赖者的撤出通知魔数（payload[0..4]；[4..8]=提供者 pid u32 LE）。
    pub const MAGIC_WITHDRAW: u32 = 0xF143_0001;
    /// 依赖者 → pm 的撤出完成 ack（payload[0..4]；[4..8]=提供者 pid）。
    pub const MAGIC_WITHDRAW_ACK: u32 = 0xF143_0002;
    /// 核心常驻服务的固定 PID（内核启动 1..=3，PM 按序启动 4..=8）。
    pub const PM_PID: usize = 1;
    pub const MM_PID: usize = 2;
    pub const IP_PID: usize = 3;
    /// pm 命令：受控转发变更类 Workspace 生命周期操作（仅授权给 SHELL_PID 或 `/bin/ws`）。
    /// 请求：`[0]=12`, `[4..8]=op u32 LE`, `[8..16]=arg1 u64 LE`, `[16..24]=arg2 u64 LE`。
    /// 回复：`[0]=12`, `[4..8]=err u32 LE`, `[8..16]=data u64 LE`。
    pub const CMD_WS_OP: u8 = 12;
    /// pm 命令：执行特权能力句柄转授与防 ABA 探针（仅授权给 SHELL_PID 或 `/bin/caps`）。
    /// 请求：`[0]=13`。
    /// 回复：`[0]=13`, `[4..8]=err u32 LE`, `[8..12]=reused_pid u32 LE`。
    pub const CMD_CHECK_HANDLE: u8 = 13;
    /// pm 命令：查询进程级可观测性指标（S3；仅授权给 SHELL_PID 或 `/bin/ps`）。
    /// 请求：`[0]=0x14`, `[4..8]=target_pid u32 LE`。
    /// 回复：32 字节紧凑编码（见 [`ProcStats`] 与 [`encode_proc_stats_reply`] / [`decode_proc_stats_reply`]）。
    pub const CMD_PROC_STATS: u8 = 0x14;
    /// pm 命令：后台异步启动 4KiB W^X PIE 作业（仅限 `SHELL_PID`，权重设为 `WEIGHT_PROC_BG = 50` 并立即返回 `(pid, job_id)`）。
    pub const CMD_EXEC_BG: u8 = 0x15;
    /// pm 命令：查询或清理后台作业表（仅限 `SHELL_PID`；`[1] = LIST_JOBS_OP_GET(0) | LIST_JOBS_OP_REAP(1)`, `[2] = slot_idx`）。
    pub const CMD_LIST_JOBS: u8 = 0x16;
    /// pm 命令：将后台作业提升至前台等待完成（`fg [job_id]`，仅限 `SHELL_PID`；提升权重至 `WEIGHT_PROC_FG = 400`）。
    pub const CMD_WAIT_JOB: u8 = 0x17;
    /// pm 命令：按 PID 或 `%job_id` 中止非系统用户进程（仅限 `SHELL_PID` 或封存 `/bin/kill`，严禁杀死 `0..=SHELL_PID`）。
    pub const CMD_KILL_JOB: u8 = 0x18;
    /// pm 命令：分阶段装载并发内核管道的一个 PIE 阶段（仅限 `SHELL_PID`；`[1] = stage_idx`, `[2] = total_stages`）。
    pub const CMD_PIPE_STAGE: u8 = 0x19;
    /// pm 命令：为已装载的 `2..=4` 个管道阶段创建 `N-1` 条内核流式环形管道并同时并发启动（仅限 `SHELL_PID`）。
    pub const CMD_PIPE_GO: u8 = 0x1A;
    /// pm 命令：F5 服务监督树故障注入与自动恢复自检（仅限 `SHELL_PID` 或封存 `/bin/caps`；`[1] = target_pid (3..=8)`）。
    /// 回复：`[0]=0x1B, [4..8]=err u32 LE, [8..12]=respawn_count u32 LE, [12..16]=aba_expired_ok u32 LE`。
    pub const CMD_SUPERVISE_FAULT: u8 = 0x1B;
    /// pm 命令：`/bin/shell` 会话注册与 2MiB 会话工作块协商（ADR-T6；仅接受 `TAG_SHELL` 进程）。
    /// 回复：`[0]=0x1C, [4..8]=err u32 LE, [8..16]=w_hpa u64 LE, [16..20]=flags u32 LE`。
    pub const CMD_SHELL_INIT: u8 = 0x1C;
    /// `CMD_SHELL_INIT` 回复标志：当前实例是顶层登录交互 Shell（槽位 0）。
    pub const SHELL_INIT_FLAG_TOP_LEVEL: u32 = 1 << 0;
    /// `CMD_SHELL_INIT` 回复标志：本次是系统冷启动首轮顶层 Shell（需执行一次 `init.sos`）。
    pub const SHELL_INIT_FLAG_FIRST_BOOT: u32 = 1 << 1;
    /// pm 命令：独立显式关机编排（ADR-T6；仅限封存 `/bin/shutdown` 或活跃 Shell 会话）。
    pub const CMD_SYSTEM_SHUTDOWN: u8 = 0x1D;
    /// pm 命令：查询 FDT 平台设备拓扑与实时 PLIC 中断计数（ADR-T9；仅限封存 `/bin/lsdev` 或活跃 Shell 会话）。
    /// 请求：`[0]=0x1E, [1]=DEV_LIST_OP_SUMMARY(0) | DEV_LIST_OP_ENTRY(1), [2]=dev_idx`。
    pub const CMD_DEV_LIST: u8 = 0x1E;
    pub const DEV_LIST_OP_SUMMARY: u8 = 0;
    pub const DEV_LIST_OP_ENTRY: u8 = 1;
    /// pm 命令：查询进程 PIE ASLR 虚拟装载基址、弹性栈预留与显式物理承诺快照（ADR-T7；仅限封存 `/bin/ps`、`/bin/caps` 或活跃 Shell 会话）。
    /// 请求：`[0]=0x1F, [4..8]=pid u32 LE`。
    pub const CMD_PROC_MAPS: u8 = 0x1F;
    /// pm 命令：查询、暂存或清除声明式“下次启动生效”启动蓝图（`ADR-T8`；仅限顶层 `/bin/ws` 或顶层 Shell 会话修改）。
    pub const CMD_BLUEPRINT: u8 = 0x20;
    pub const BLUEPRINT_OP_STATUS: u8 = 0;
    pub const BLUEPRINT_OP_STAGE: u8 = 1;
    pub const BLUEPRINT_OP_CLEAR: u8 = 2;
    /// `service-assembler` -> `service-pm` 镜像同步 `ActionMutation`（`ADR-T3` × `F5`：供 `service-ipc-reg` 监督重拉后确定性回放）。
    pub const CMD_MIRROR_ACTION: u8 = 0x21;
    /// `service-assembler` -> `service-pm`：在独立硬件隔离的原生检疫沙盒 Workspace 中试跑待准入候选包并返回 S3 行为审计报告（`E3-S4`）。
    pub const CMD_QUARANTINE_TRIAL: u8 = 0x22;
    /// 顶层 `/bin/free --drop-caches` 或顶层 Shell -> `service-pm`：零信任鉴权后通知 `service-mm` 清空全工作区可丢弃缓存页（`E2`）。
    pub const CMD_DROP_CACHES: u8 = 0x23;
    /// ADR-T10：分页查询本工作区活跃内核线程快照（仅限活跃 Shell 会话、封存 `/bin/ps`、`/bin/top` 或 `/bin/caps`）。
    /// 请求：`[0]=0x24, [1]=start_tid (0..64), [2]=filter_pid (0=全部)`。
    /// 回复：`[0]=0x24, [1]=status as u8, [2]=count (0..=2), [3]=next_tid (0..=64)`，后随最多 2 条 `(ThreadInfoSnap u64, proc_tag u32)`。
    pub const CMD_THREAD_LIST: u8 = 0x24;
    /// PM -> 受监督服务（`3..=8`）内部硬件护栏页故障触发指令（仅接受 `sender == PM_PID`）。
    pub const CMD_INJECT_FAULT: u8 = 0xFE;

    /// 并发可重入 `/bin/shell` 会话表槽位上限（ADR-T6：1 顶层 + 最多 3 层嵌套子 Shell）。
    pub const MAX_SHELL_SESSIONS: usize = 4;
    /// 并发 Shell 作业表上限（1 个前台 + 最多 7 个后台 `&` 作业）。
    pub const MAX_JOBS: usize = 8;
    /// 作业表中保存的命令名最大字节数（紧凑装入 32B IPC 消息）。
    pub const JOB_NAME_MAX: usize = 16;
    /// 作业状态码。
    pub const JOB_STATE_RUNNING: u8 = 1;
    pub const JOB_STATE_DONE: u8 = 2;
    /// `CMD_LIST_JOBS` 子操作码。
    pub const LIST_JOBS_OP_GET: u8 = 0;
    pub const LIST_JOBS_OP_REAP: u8 = 1;
    /// `CMD_KILL_JOB` 目标类型。
    pub const KILL_TARGET_PID: u8 = 0;
    pub const KILL_TARGET_JOB: u8 = 1;

    /// 后台作业表条目快照（32B IPC 紧凑编解码，供 `shell` `jobs` 内建命令读取）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct JobInfo {
        pub job_id: u16,
        pub pid: u16,
        pub state: u8,
        pub is_bg: bool,
        pub exit_status: u32,
        pub name_len: u8,
        pub name: [u8; JOB_NAME_MAX],
    }

    impl JobInfo {
        pub const EMPTY: Self = Self {
            job_id: 0,
            pid: 0,
            state: 0,
            is_bg: false,
            exit_status: 0,
            name_len: 0,
            name: [0; JOB_NAME_MAX],
        };

        pub fn name_bytes(&self) -> &[u8] {
            let n = (self.name_len as usize).min(JOB_NAME_MAX);
            &self.name[..n]
        }
    }

    pub fn encode_job_info_reply(
        payload: &mut [u8; 32],
        status: shared::Error,
        info: Option<&JobInfo>,
    ) {
        *payload = [0u8; 32];
        payload[0] = CMD_LIST_JOBS;
        payload[1] = status as u8;
        if let Some(j) = info {
            payload[2] = j.state;
            payload[3] = j.name_len.min(JOB_NAME_MAX as u8);
            payload[4..6].copy_from_slice(&j.job_id.to_le_bytes());
            payload[6..8].copy_from_slice(&j.pid.to_le_bytes());
            payload[8..12].copy_from_slice(&j.exit_status.to_le_bytes());
            payload[12..12 + JOB_NAME_MAX].copy_from_slice(&j.name);
            payload[28] = u8::from(j.is_bg);
        }
    }

    pub fn decode_job_info_reply(payload: &[u8; 32]) -> Result<JobInfo, shared::Error> {
        if payload[0] != CMD_LIST_JOBS {
            return Err(shared::Error::InvalidArg);
        }
        let code = payload[1] as usize;
        if code > shared::Error::BrokenPipe as usize {
            return Err(shared::Error::InvalidArg);
        }
        let status = shared::error_from_code(code);
        if status != shared::Error::Success {
            return Err(status);
        }
        let mut name = [0u8; JOB_NAME_MAX];
        name.copy_from_slice(&payload[12..12 + JOB_NAME_MAX]);
        Ok(JobInfo {
            job_id: u16::from_le_bytes([payload[4], payload[5]]),
            pid: u16::from_le_bytes([payload[6], payload[7]]),
            state: payload[2],
            is_bg: payload[28] != 0,
            exit_status: u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]),
            name_len: payload[3].min(JOB_NAME_MAX as u8),
            name,
        })
    }

    /// S3 进程级低开销可观测性快照（合并微内核遥测与 `service-pm` 能力/弹性栈/注意力权重计数）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ProcStats {
        pub syscalls: u32,
        pub ipc_sent: u32,
        pub ipc_recv: u32,
        pub ipc_bytes: u32,
        pub page_faults: u16,
        pub stack_grows: u16,
        pub cap_checks: u16,
        pub cap_denials: u16,
        pub mapped_pages: u16,
        pub state: u16,
        pub weight: u16,
    }

    pub fn encode_proc_stats_reply(
        payload: &mut [u8; 32],
        status: shared::Error,
        stats: Option<&ProcStats>,
    ) {
        *payload = [0u8; 32];
        payload[0] = CMD_PROC_STATS;
        payload[1] = status as u8;
        if let Some(s) = stats {
            payload[2..4].copy_from_slice(&s.weight.to_le_bytes());
            payload[4..8].copy_from_slice(&s.syscalls.to_le_bytes());
            payload[8..12].copy_from_slice(&s.ipc_sent.to_le_bytes());
            payload[12..16].copy_from_slice(&s.ipc_recv.to_le_bytes());
            payload[16..20].copy_from_slice(&s.ipc_bytes.to_le_bytes());
            payload[20..22].copy_from_slice(&s.page_faults.to_le_bytes());
            payload[22..24].copy_from_slice(&s.stack_grows.to_le_bytes());
            payload[24..26].copy_from_slice(&s.cap_checks.to_le_bytes());
            payload[26..28].copy_from_slice(&s.cap_denials.to_le_bytes());
            payload[28..30].copy_from_slice(&s.mapped_pages.to_le_bytes());
            payload[30..32].copy_from_slice(&s.state.to_le_bytes());
        }
    }

    pub fn decode_proc_stats_reply(payload: &[u8; 32]) -> Result<ProcStats, shared::Error> {
        if payload[0] != CMD_PROC_STATS {
            return Err(shared::Error::InvalidArg);
        }
        let code = payload[1] as usize;
        if code > shared::Error::BrokenPipe as usize {
            return Err(shared::Error::InvalidArg);
        }
        let status = shared::error_from_code(code);
        if status != shared::Error::Success {
            return Err(status);
        }
        Ok(ProcStats {
            syscalls: u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]),
            ipc_sent: u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]),
            ipc_recv: u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]),
            ipc_bytes: u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]),
            page_faults: u16::from_le_bytes([payload[20], payload[21]]),
            stack_grows: u16::from_le_bytes([payload[22], payload[23]]),
            cap_checks: u16::from_le_bytes([payload[24], payload[25]]),
            cap_denials: u16::from_le_bytes([payload[26], payload[27]]),
            mapped_pages: u16::from_le_bytes([payload[28], payload[29]]),
            state: u16::from_le_bytes([payload[30], payload[31]]),
            weight: u16::from_le_bytes([payload[2], payload[3]]),
        })
    }

    pub fn encode_dev_list_summary_reply(
        payload: &mut [u8; 32],
        status: shared::Error,
        summary: Option<(shared::dev_info::DevSummary, u32)>,
    ) {
        *payload = [0u8; 32];
        payload[0] = CMD_DEV_LIST;
        payload[1] = DEV_LIST_OP_SUMMARY;
        payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
        if let Some((sum, caller_ws)) = summary {
            payload[8..16].copy_from_slice(&sum.pack().to_le_bytes());
            payload[16..20].copy_from_slice(&caller_ws.to_le_bytes());
        }
    }

    pub fn decode_dev_list_summary_reply(
        payload: &[u8; 32],
    ) -> Result<(shared::dev_info::DevSummary, u32), shared::Error> {
        if payload[0] != CMD_DEV_LIST || payload[1] != DEV_LIST_OP_SUMMARY {
            return Err(shared::Error::InvalidArg);
        }
        let code = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
        if code > shared::Error::BrokenPipe as usize {
            return Err(shared::Error::InvalidArg);
        }
        let status = shared::error_from_code(code);
        if status != shared::Error::Success {
            return Err(status);
        }
        let packed = u64::from_le_bytes([
            payload[8],
            payload[9],
            payload[10],
            payload[11],
            payload[12],
            payload[13],
            payload[14],
            payload[15],
        ]);
        let caller_ws = u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]);
        Ok((shared::dev_info::DevSummary::unpack(packed), caller_ws))
    }

    pub fn encode_dev_list_entry_reply(
        payload: &mut [u8; 32],
        status: shared::Error,
        entry: Option<(shared::dev_info::DevEntryInfo, u8)>,
    ) {
        *payload = [0u8; 32];
        payload[0] = CMD_DEV_LIST;
        payload[1] = DEV_LIST_OP_ENTRY;
        payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
        if let Some((dev, driver_pid)) = entry {
            payload[8..16].copy_from_slice(&dev.pack_word0().to_le_bytes());
            payload[16..24].copy_from_slice(&dev.pack_word1().to_le_bytes());
            payload[24] = driver_pid;
        }
    }

    pub fn decode_dev_list_entry_reply(
        payload: &[u8; 32],
    ) -> Result<(shared::dev_info::DevEntryInfo, u8), shared::Error> {
        if payload[0] != CMD_DEV_LIST || payload[1] != DEV_LIST_OP_ENTRY {
            return Err(shared::Error::InvalidArg);
        }
        let code = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
        if code > shared::Error::BrokenPipe as usize {
            return Err(shared::Error::InvalidArg);
        }
        let status = shared::error_from_code(code);
        if status != shared::Error::Success {
            return Err(status);
        }
        let w0 = u64::from_le_bytes([
            payload[8],
            payload[9],
            payload[10],
            payload[11],
            payload[12],
            payload[13],
            payload[14],
            payload[15],
        ]);
        let w1 = u64::from_le_bytes([
            payload[16],
            payload[17],
            payload[18],
            payload[19],
            payload[20],
            payload[21],
            payload[22],
            payload[23],
        ]);
        Ok((shared::dev_info::DevEntryInfo::unpack(w0, w1), payload[24]))
    }

    /// ADR-T7 单进程 Sv39 虚拟装载布局与显式物理页承诺快照（32B IPC 紧凑编解码，供 `ps maps` 查询）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ProcMapInfo {
        pub pie_base: usize,
        pub mapped_pages: u16,
        pub reserved_pages: u16,
        pub stack_grows: u16,
        pub tag: u32,
        pub entropy: u8,
        pub is_pie: bool,
    }

    pub fn encode_proc_maps_reply(
        payload: &mut [u8; 32],
        status: shared::Error,
        info: Option<&ProcMapInfo>,
    ) {
        *payload = [0u8; 32];
        payload[0] = CMD_PROC_MAPS;
        payload[1] = status as u8;
        if let Some(m) = info {
            payload[2] = m.entropy;
            payload[3] = u8::from(m.is_pie);
            payload[4..8].copy_from_slice(&m.tag.to_le_bytes());
            payload[8..16].copy_from_slice(&(m.pie_base as u64).to_le_bytes());
            payload[16..18].copy_from_slice(&m.mapped_pages.to_le_bytes());
            payload[18..20].copy_from_slice(&m.reserved_pages.to_le_bytes());
            payload[20..22].copy_from_slice(&m.stack_grows.to_le_bytes());
        }
    }

    pub fn decode_proc_maps_reply(payload: &[u8; 32]) -> Result<ProcMapInfo, shared::Error> {
        if payload[0] != CMD_PROC_MAPS {
            return Err(shared::Error::InvalidArg);
        }
        let code = payload[1] as usize;
        if code > shared::Error::BrokenPipe as usize {
            return Err(shared::Error::InvalidArg);
        }
        let status = shared::error_from_code(code);
        if status != shared::Error::Success {
            return Err(status);
        }
        let pie_base = u64::from_le_bytes([
            payload[8],
            payload[9],
            payload[10],
            payload[11],
            payload[12],
            payload[13],
            payload[14],
            payload[15],
        ]) as usize;
        Ok(ProcMapInfo {
            pie_base,
            mapped_pages: u16::from_le_bytes([payload[16], payload[17]]),
            reserved_pages: u16::from_le_bytes([payload[18], payload[19]]),
            stack_grows: u16::from_le_bytes([payload[20], payload[21]]),
            tag: u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]),
            entropy: payload[2],
            is_pie: payload[3] != 0,
        })
    }

    /// ADR-T10 单条内核线程列表快照（紧凑打包进 32B IPC 消息，每页最多 2 条）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ThreadListEntry {
        pub snap: shared::ThreadInfoSnap,
        pub proc_tag: u32,
    }

    pub fn encode_thread_list_reply(
        payload: &mut [u8; 32],
        status: shared::Error,
        entries: &[ThreadListEntry],
        next_tid: u8,
    ) {
        *payload = [0u8; 32];
        payload[0] = CMD_THREAD_LIST;
        payload[1] = status as u8;
        if status != shared::Error::Success {
            return;
        }
        let count = entries.len().min(2);
        payload[2] = count as u8;
        payload[3] = next_tid;
        for (i, entry) in entries.iter().take(2).enumerate() {
            let base = 8 + i * 12;
            payload[base..base + 8].copy_from_slice(&entry.snap.pack().to_le_bytes());
            payload[base + 8..base + 12].copy_from_slice(&entry.proc_tag.to_le_bytes());
        }
    }

    pub fn decode_thread_list_reply(
        payload: &[u8; 32],
    ) -> Result<([ThreadListEntry; 2], usize, u8), shared::Error> {
        if payload[0] != CMD_THREAD_LIST {
            return Err(shared::Error::InvalidArg);
        }
        let code = payload[1] as usize;
        if code > shared::Error::BrokenPipe as usize {
            return Err(shared::Error::InvalidArg);
        }
        let status = shared::error_from_code(code);
        if status != shared::Error::Success {
            return Err(status);
        }
        let count = (payload[2] as usize).min(2);
        let next_tid = payload[3];
        let mut out = [ThreadListEntry::default(); 2];
        for (i, slot) in out.iter_mut().enumerate().take(count) {
            let base = 8 + i * 12;
            let raw = u64::from_le_bytes([
                payload[base],
                payload[base + 1],
                payload[base + 2],
                payload[base + 3],
                payload[base + 4],
                payload[base + 5],
                payload[base + 6],
                payload[base + 7],
            ]);
            let tag = u32::from_le_bytes([
                payload[base + 8],
                payload[base + 9],
                payload[base + 10],
                payload[base + 11],
            ]);
            *slot = ThreadListEntry {
                snap: shared::ThreadInfoSnap::unpack(raw),
                proc_tag: tag,
            };
        }
        Ok((out, count, next_tid))
    }

    #[cfg(test)]
    mod proc_stats_tests {
        use super::*;

        #[test]
        fn proc_stats_reply_roundtrips_all_fields_and_errors() {
            let mut payload = [0xAAu8; 32];
            let s = ProcStats {
                syscalls: 123_456,
                ipc_sent: 789,
                ipc_recv: 654,
                ipc_bytes: 57_720,
                page_faults: 5,
                stack_grows: 4,
                cap_checks: 42,
                cap_denials: 3,
                mapped_pages: 19,
                state: 2,
                weight: 400,
            };
            encode_proc_stats_reply(&mut payload, shared::Error::Success, Some(&s));
            assert_eq!(payload[0], CMD_PROC_STATS);
            assert_eq!(decode_proc_stats_reply(&payload), Ok(s));

            encode_proc_stats_reply(&mut payload, shared::Error::CapDenied, None);
            assert_eq!(decode_proc_stats_reply(&payload), Err(shared::Error::CapDenied));

            payload[0] = 0;
            assert_eq!(decode_proc_stats_reply(&payload), Err(shared::Error::InvalidArg));
        }

        #[test]
        fn job_info_reply_roundtrips_running_done_and_errors() {
            let mut payload = [0x55u8; 32];
            let mut name = [0u8; JOB_NAME_MAX];
            name[..5].copy_from_slice(b"sleep");
            let j = JobInfo {
                job_id: 3,
                pid: 14,
                state: JOB_STATE_DONE,
                is_bg: true,
                exit_status: 137,
                name_len: 5,
                name,
            };
            encode_job_info_reply(&mut payload, shared::Error::Success, Some(&j));
            let dec = decode_job_info_reply(&payload).unwrap();
            assert_eq!(dec, j);
            assert_eq!(dec.name_bytes(), b"sleep");

            encode_job_info_reply(&mut payload, shared::Error::NotFound, None);
            assert_eq!(decode_job_info_reply(&payload), Err(shared::Error::NotFound));
        }

        #[test]
        fn dev_list_replies_roundtrip_summary_and_entries() {
            let mut payload = [0xCCu8; 32];
            let sum = shared::dev_info::DevSummary {
                dev_count: 7,
                cpu_count: 2,
                via_dtb: true,
                ram_mib: 512,
                timebase_hz: 10_000_000,
            };
            encode_dev_list_summary_reply(&mut payload, shared::Error::Success, Some((sum, 1)));
            assert_eq!(decode_dev_list_summary_reply(&payload), Ok((sum, 1)));

            let dev = shared::dev_info::DevEntryInfo {
                dev_class: shared::dev_info::DEV_CLASS_VIRTIO_BLK,
                irq: 4,
                owner_ws: 0,
                version: 1,
                mmio_base: 0x1000_4000,
                mmio_size: 0x1000,
                irq_count: 99,
            };
            encode_dev_list_entry_reply(&mut payload, shared::Error::Success, Some((dev, 5)));
            assert_eq!(decode_dev_list_entry_reply(&payload), Ok((dev, 5)));
            encode_dev_list_entry_reply(&mut payload, shared::Error::CapDenied, None);
            assert_eq!(decode_dev_list_entry_reply(&payload), Err(shared::Error::CapDenied));
        }

        #[test]
        fn proc_maps_reply_roundtrips_all_fields_and_errors() {
            let mut payload = [0xEEu8; 32];
            let m = ProcMapInfo {
                pie_base: 0x48c8_0000,
                mapped_pages: 17,
                reserved_pages: 13,
                stack_grows: 1,
                tag: u32::from_le_bytes(*b"shel"),
                entropy: crate::aslr::EntropyQuality::DegradedNoEntropy as u8,
                is_pie: true,
            };
            encode_proc_maps_reply(&mut payload, shared::Error::Success, Some(&m));
            assert_eq!(payload[0], CMD_PROC_MAPS);
            assert_eq!(decode_proc_maps_reply(&payload), Ok(m));

            encode_proc_maps_reply(&mut payload, shared::Error::CapDenied, None);
            assert_eq!(decode_proc_maps_reply(&payload), Err(shared::Error::CapDenied));

            payload[0] = 0;
            assert_eq!(decode_proc_maps_reply(&payload), Err(shared::Error::InvalidArg));
        }

        #[test]
        fn thread_list_reply_roundtrips_entries_and_errors() {
            let mut payload = [0xAAu8; 32];
            let entries = [
                ThreadListEntry {
                    snap: shared::ThreadInfoSnap {
                        tid: 9,
                        pid: 9,
                        state: shared::THREAD_STATE_READY,
                        isa_tag: shared::ISA_TAG_RV64GC,
                        eff_weight: 400,
                        tid_gen: 3,
                    },
                    proc_tag: u32::from_le_bytes(*b"shel"),
                },
                ThreadListEntry {
                    snap: shared::ThreadInfoSnap {
                        tid: 18,
                        pid: 11,
                        state: shared::THREAD_STATE_BLOCKED_FUTEX,
                        isa_tag: shared::ISA_TAG_RV64V,
                        eff_weight: 200,
                        tid_gen: 7,
                    },
                    proc_tag: u32::from_le_bytes(*b"caps"),
                },
            ];
            encode_thread_list_reply(&mut payload, shared::Error::Success, &entries, 19);
            let (dec, count, next_tid) = decode_thread_list_reply(&payload).unwrap();
            assert_eq!(count, 2);
            assert_eq!(next_tid, 19);
            assert_eq!(dec, entries);

            encode_thread_list_reply(&mut payload, shared::Error::CapDenied, &[], 0);
            assert_eq!(
                decode_thread_list_reply(&payload),
                Err(shared::Error::CapDenied)
            );
        }
    }
}

/// service-pm Capability 权限命令组协议（CAP = 权限位集 + UserID + 时限）。
pub mod cap_protocol {
    pub const CMD_CAP_QUERY: u8 = 0xC4;
    /// CAP_QUERY 回复：实际进程的稳定包名称 ID（u32）；0 为普通进程。
    pub const CAP_QUERY_PACKAGE_OFF: usize = 16;
    pub const CMD_CAP_GRANT: u8 = 0xC5;
    pub const CMD_CAP_REVOKE: u8 = 0xC6;
    pub const CMD_SYSTEM_REQUEST: u8 = 0xC7;
    /// 可信 caps 命令给当前 Workspace 包授予/撤销 SAFE。
    /// 请求：`[0]=CMD_PKG_SAFE`、`[1]=op`（`PKG_SAFE_GRANT=1` / `PKG_SAFE_REVOKE=2`）、
    /// `[2]=name_len`（`1..=PKG_SAFE_NAME_MAX`）、`[4..8]=ttl_ms u32 LE`（grant 时 >0，revoke 时 0）、
    /// `[8..32]`=包标识 UTF-8 字节（官方包 `<name>` 或第三方 `<source>/<name>`）。
    /// 回复：`[0]=CMD_PKG_SAFE`、`[4..8]=shared::Error u32 LE`。
    pub const CMD_PKG_SAFE: u8 = 0xC8;
    pub const PKG_SAFE_GRANT: u8 = 1;
    pub const PKG_SAFE_REVOKE: u8 = 2;
    pub const PKG_SAFE_NAME_MAX: usize = 24;
    /// 声明式 CAP 权限集模板管理命令（GET / REGISTER / APPLY）。
    pub const CMD_CAP_TEMPLATE: u8 = 0xC9;
    /// 铸造一次性、有时限、限定操作码的受控 SYSTEM 配置变更凭证。
    pub const CMD_SYSTEM_TICKET: u8 = 0xCA;
    /// 只读查询当前 Workspace 的 SYSTEM 策略（max_safe_ttl_ms / user_caps）。
    pub const CMD_SYSTEM_POLICY: u8 = 0xCB;
    /// ADR-T5：按正交四元组 `Principal` 与路径前缀 / 服务标签作用域查询有效授权（见 [`crate::grant`]）。
    pub const CMD_CAP_QUERY_SCOPED: u8 = 0xCC;
    /// ADR-T5：授予或按单调收窄（`GRANT_FLAG_DELEGATE`）转授作用域化 `ScopedGrant`。
    pub const CMD_CAP_GRANT_SCOPED: u8 = 0xCD;
    /// ADR-T5：按权限位与路径前缀 / 服务标签作用域撤销 `ScopedGrant`。
    pub const CMD_CAP_REVOKE_SCOPED: u8 = 0xCE;
    /// ADR-T5：查询目标进程正交四元组 `Principal` 与当前活跃 `ScopedGrant` 清单（供 `/bin/caps grants` 观测）。
    pub const CMD_CAP_LIST_GRANTS: u8 = 0xCF;

    /// `CMD_CAP_TEMPLATE` 子操作码（编码于 `payload[1]` 高 3 位）。
    pub const TMPL_OP_GET: u32 = 1;
    pub const TMPL_OP_REGISTER: u32 = 2;
    pub const TMPL_OP_APPLY: u32 = 3;

    /// `CMD_SYSTEM_TICKET` / `CMD_SYSTEM_REQUEST` 允许的受控配置变更白名单操作码。
    pub const SYS_OP_SET_MAX_SAFE_TTL: u32 = 1;
    pub const SYS_OP_SET_USER_CAPS: u32 = 2;
    pub const SYS_OP_SET_WS_QUOTA: u32 = 3;
    /// K4×S2：切换 `service-ipc-reg` 实验性（`Experimental`）驱动/服务接口调用策略（arg1 = 0 关 | 1 开）。
    pub const SYS_OP_SET_EXPERIMENTAL: u32 = 4;

    /// 存储资源读权限（store checkout 访问点拦截）。
    pub const CAP_STORE_READ: u32 = 1 << 0;
    /// IPC 使用权限。
    pub const CAP_IPC_USE: u32 = 1 << 1;
    /// 文件系统读权限（vfs LS/STAT/READ 访问点拦截）。
    pub const CAP_FS_READ: u32 = 1 << 2;
    /// 文件系统写权限（vfs WRITE/MKDIR/RM/SNAPSHOT/ROLLBACK 访问点拦截）。
    pub const CAP_FS_WRITE: u32 = 1 << 3;
    /// Workspace `/safe` 高敏受保护空间访问权限（须携带显式时限授权）。
    pub const CAP_SAFE_ACCESS: u32 = 1 << 4;

    /// 单用户标签（同一 Workspace 内共享用户身份）。
    pub const USER_ID: u32 = 0x7573_6572; // "user"
    /// 指向发起调用的工具所属父 Shell 会话 PID 的动态目标哨兵（ADR-T6：供嵌套 Shell 下 `/bin/caps` 定位当前会话）。
    pub const CAP_TARGET_CALLER_SHELL: u32 = 0xFFFF_FFFE;
    /// cap_revoke 的用户级目标哨兵（只影响此后新创建的进程快照，不影响已建进程）。
    pub const CAP_TARGET_USER: u32 = 0xFFFF_FFFF;
}

/// service-mm 内存管理协议。
pub mod mm_protocol {
    pub const CMD_ALLOC: u8 = 1;
    pub const CMD_FREE: u8 = 2;
    /// VFS 可用零 HPA 和 [28..32] 中的发送者 PID 映射应用工作块。成功回复 [16..24] 为该块 HPA。
    pub const CMD_MAP: u8 = 4;
    pub const CMD_RECLAIM: u8 = 5;
    pub const CMD_SHUTDOWN: u8 = 6;
    /// 分配单个已清零 4KiB 物理页：
    /// 请求：`payload[1]=flags (ALLOC_PAGE_CONSUME_COMMIT)`、`payload[4..8]=target_pid u32 LE`、
    /// `payload[8..16]=target_va u64 LE`、`payload[16..24]=caller_scratch_va u64 LE`
    /// （非 0 时将该页 RW 映射至调用者的 `caller_scratch_va` 以便填页）。
    /// 回复：`payload[0]=7`、`payload[4..8]=err u32`、`payload[8..16]=target_va u64`、`payload[16..24]=page_gpa u64`。
    pub const CMD_ALLOC_PAGE: u8 = 7;
    /// `CMD_ALLOC_PAGE` 标志：优先从 `target_pid` 已承诺的未物化页配额（`committed_reserve`）扣减物化（用于 K2 弹性栈按需缺页）。
    pub const ALLOC_PAGE_CONSUME_COMMIT: u8 = 1 << 0;
    /// 释放单个 4KiB 物理页（按 `page_gpa`）：
    /// 请求：`payload[4..12]=page_gpa u64 LE`。
    /// 回复：`payload[0]=8`、`payload[4..8]=err u32`。
    pub const CMD_FREE_PAGE: u8 = 8;
    /// 查询内存池状态：
    /// 回复：`payload[0]=9`、`payload[4..8]=0`、`payload[8..16]=free_2m_blocks u64`、`payload[16..24]=used_4k_pages u64`。
    pub const CMD_MM_STATS: u8 = 9;
    /// 查询内存池详细遥测（只读，任意调用方可读）：
    /// 回复 32 字节紧凑编码（见 [`MemInfo`] 与 [`encode_mem_info_reply`] / [`decode_mem_info_reply`]）：
    /// `[0]=CMD_MEM_INFO`、`[1]=status as u8`、`[2..4]=reserved_pages u16 LE`、`[4..8]=block_total`、
    /// `[8..12]=block_used`、`[12..16]=page_total`、`[16..20]=page_used`、`[20..24]=block_bytes_kib (2048)`、
    /// `[24..28]=page_bytes_kib (4)`、`[28..30]=committed_pages u16 LE`、`[30..32]=capacity_pages u16 LE`。
    pub const CMD_MEM_INFO: u8 = 10;
    /// 协同在线缩容（仅限 `PM_PID`）：校验当前活动尾部 `units` 个 2MiB 帧完全空闲且缩容后仍能兑现全部已承诺页。
    /// 请求：`[4..8] = units u32 LE`；回复：`[0]=11, [4..8]=err u32 LE, [8..16]=active_frames u64 LE`。
    pub const CMD_MM_SHRINK: u8 = 11;
    /// ADR-T7 显式物理内存承诺账本操作（拒绝无担保匿名可写 Overcommit）：
    /// 请求：`[0]=12, [1]=op (COMMIT_OP_*), [4..8]=target_pid u32 LE, [8..12]=pages u32 LE`；
    /// 回复：`[0]=12, [4..8]=err u32 LE, [8..16]=proc_reserved u64 LE, [16..24]= (committed_total | (capacity_total << 32)) u64 LE`。
    pub const CMD_MM_COMMIT: u8 = 12;
    /// ADR-T4：将 `PM_PID` 代为分配的 2MiB 工作块绑定或解绑至实际租约持有进程（仅限 `PM_PID`）。
    /// 请求：`[0]=13, [4..8]=tenant_pid u32 LE (0=解绑), [8..16]=block_gpa u64 LE, [16..24]=tenant_va u64 LE`。
    pub const CMD_LEASE_BIND: u8 = 13;
    /// Phase 3 `E2` 分级可丢弃 4KiB 缓存页目录与按需回收操作：
    /// `payload[1] = CACHE_OP_STATS(0) | CACHE_OP_PUT(1) | CACHE_OP_GET(2) | CACHE_OP_DROP(3)`。
    pub const CMD_MM_CACHE: u8 = 14;
    pub const CACHE_OP_STATS: u8 = 0;
    pub const CACHE_OP_PUT: u8 = 1;
    pub const CACHE_OP_GET: u8 = 2;
    pub const CACHE_OP_DROP: u8 = 3;
    pub const CACHE_DROP_SELF: u8 = 0;
    pub const CACHE_DROP_ALL: u8 = 1;
    /// ADR-T10：子线程专属 64KiB 弹性栈槽（4KiB 未映射 Guard Page + 2 页初始物理栈 + 13 页显式物理承诺预留）申请与释放：
    /// - `ALLOC` (`payload[1]=1, payload[2]=req_slot (0xFF=自动)`): 回复 `val0=slot, val1=stack_top_va`；
    /// - `FREE`  (`payload[1]=2, payload[2]=slot, payload[4..8]=owner_pid (0=sender)`): 解映射并回收该槽全部已物化页与剩余承诺预留，回复 `val0=freed_pages`。
    pub const CMD_THREAD_STACK: u8 = 15;
    pub const THREAD_STACK_OP_ALLOC: u8 = 1;
    pub const THREAD_STACK_OP_FREE: u8 = 2;
    /// ADR-T4：`CMD_MAP` `expected_owner`（`payload[28..32]`）受控内部已验权代理哨兵，
    /// **仅允许** `ST_PID` 在响应已于边缘验权的 `VFS_PID` / `ASM_PID` 内部转发请求时使用（外部进程恒返 `CapDenied`）。
    pub const MM_MAP_OWNER_VERIFIED_PROXY: u32 = 0xFFFF_FFFF;
    /// 将目标进程未物化承诺页设为指定值（仅限 `PM_PID` 进程准入期调用）。
    pub const COMMIT_OP_SET: u8 = 0;
    /// 为自身（或 `PM_PID` 代为）追加未物化匿名可写页承诺（超出工作区空闲物理页时立即返回 `Error::NoSpace`）。
    pub const COMMIT_OP_ADD: u8 = 1;
    /// 释放自身（或 `PM_PID` 代为）尚未物化的承诺页配额。
    pub const COMMIT_OP_SUB: u8 = 2;
    /// 只读查询目标进程未物化承诺页与全工作区 `(committed_total, capacity_total)`。
    pub const COMMIT_OP_QUERY: u8 = 3;
    /// 单进程允许显式预承诺的最大未物化 4KiB 页数（`512 页 = 2 MiB`）。
    pub const MAX_PROC_COMMIT_PAGES: usize = 512;
    /// K2 弹性用户栈虚拟预留总页数（`64 KiB = 16 × 4 KiB`）与启动准入期需预承诺的懒加载页数（`16 - 2 = 14 页 = 56 KiB`）。
    pub const ELASTIC_STACK_MAX_PAGES: usize = 16;
    pub const ELASTIC_STACK_RESERVE_PAGES: usize =
        ELASTIC_STACK_MAX_PAGES - crate::elf::INITIAL_STACK_PAGES;

    /// `service-mm` 只读内存池与 ADR-T7 物理承诺遥测快照（供 `/bin/free` 等工具查询）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct MemInfo {
        pub block_total: u32,
        pub block_used: u32,
        pub page_total: u32,
        pub page_used: u32,
        pub block_bytes_kib: u32,
        pub page_bytes_kib: u32,
        pub reserved_pages: u16,
        pub committed_pages: u16,
        pub capacity_pages: u16,
    }

    pub fn encode_mem_info_reply(
        payload: &mut [u8; 32],
        status: shared::Error,
        info: Option<&MemInfo>,
    ) {
        *payload = [0u8; 32];
        payload[0] = CMD_MEM_INFO;
        payload[1] = status as u8;
        if let Some(m) = info {
            payload[2..4].copy_from_slice(&m.reserved_pages.to_le_bytes());
            payload[4..8].copy_from_slice(&m.block_total.to_le_bytes());
            payload[8..12].copy_from_slice(&m.block_used.to_le_bytes());
            payload[12..16].copy_from_slice(&m.page_total.to_le_bytes());
            payload[16..20].copy_from_slice(&m.page_used.to_le_bytes());
            payload[20..24].copy_from_slice(&m.block_bytes_kib.to_le_bytes());
            payload[24..28].copy_from_slice(&m.page_bytes_kib.to_le_bytes());
            payload[28..30].copy_from_slice(&m.committed_pages.to_le_bytes());
            payload[30..32].copy_from_slice(&m.capacity_pages.to_le_bytes());
        }
    }

    pub fn decode_mem_info_reply(payload: &[u8; 32]) -> Result<MemInfo, shared::Error> {
        if payload[0] != CMD_MEM_INFO {
            return Err(shared::Error::InvalidArg);
        }
        let code = payload[1] as usize;
        if code > shared::Error::BrokenPipe as usize {
            return Err(shared::Error::InvalidArg);
        }
        let status = shared::error_from_code(code);
        if status != shared::Error::Success {
            return Err(status);
        }
        Ok(MemInfo {
            block_total: u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]),
            block_used: u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]),
            page_total: u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]),
            page_used: u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]),
            block_bytes_kib: u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]),
            page_bytes_kib: u32::from_le_bytes([payload[24], payload[25], payload[26], payload[27]]),
            reserved_pages: u16::from_le_bytes([payload[2], payload[3]]),
            committed_pages: u16::from_le_bytes([payload[28], payload[29]]),
            capacity_pages: u16::from_le_bytes([payload[30], payload[31]]),
        })
    }

    /// Phase 3 `E2` 分级物理页池（Pinned vs. Discardable）与无损驱逐遥测快照（32B 紧凑线编码）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TieredCacheStats {
        pub discardable_pages: u16,
        pub pinned_pages: u16,
        pub cache_slots_used: u16,
        pub cache_slots_cap: u16,
        pub active_frames: u16,
        pub cache_hits: u32,
        pub cache_misses: u32,
        pub evicted_pages: u32,
        pub reclaimed_frames: u32,
        pub dropped_pages: u32,
    }

    pub fn encode_tier_stats_reply(
        payload: &mut [u8; 32],
        status: shared::Error,
        stats: Option<&TieredCacheStats>,
    ) {
        *payload = [0u8; 32];
        payload[0] = CMD_MM_CACHE;
        payload[1] = status as u8;
        if let Some(s) = stats {
            payload[2..4].copy_from_slice(&s.discardable_pages.to_le_bytes());
            payload[4..6].copy_from_slice(&s.pinned_pages.to_le_bytes());
            payload[6..8].copy_from_slice(&s.cache_slots_used.to_le_bytes());
            payload[8..10].copy_from_slice(&s.cache_slots_cap.to_le_bytes());
            payload[10..12].copy_from_slice(&s.active_frames.to_le_bytes());
            payload[12..16].copy_from_slice(&s.cache_hits.to_le_bytes());
            payload[16..20].copy_from_slice(&s.cache_misses.to_le_bytes());
            payload[20..24].copy_from_slice(&s.evicted_pages.to_le_bytes());
            payload[24..28].copy_from_slice(&s.reclaimed_frames.to_le_bytes());
            payload[28..32].copy_from_slice(&s.dropped_pages.to_le_bytes());
        }
    }

    pub fn decode_tier_stats_reply(payload: &[u8; 32]) -> Result<TieredCacheStats, shared::Error> {
        if payload[0] != CMD_MM_CACHE {
            return Err(shared::Error::InvalidArg);
        }
        let code = payload[1] as usize;
        if code > shared::Error::BrokenPipe as usize {
            return Err(shared::Error::InvalidArg);
        }
        let status = shared::error_from_code(code);
        if status != shared::Error::Success {
            return Err(status);
        }
        Ok(TieredCacheStats {
            discardable_pages: u16::from_le_bytes([payload[2], payload[3]]),
            pinned_pages: u16::from_le_bytes([payload[4], payload[5]]),
            cache_slots_used: u16::from_le_bytes([payload[6], payload[7]]),
            cache_slots_cap: u16::from_le_bytes([payload[8], payload[9]]),
            active_frames: u16::from_le_bytes([payload[10], payload[11]]),
            cache_hits: u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]),
            cache_misses: u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]),
            evicted_pages: u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]),
            reclaimed_frames: u32::from_le_bytes([payload[24], payload[25], payload[26], payload[27]]),
            dropped_pages: u32::from_le_bytes([payload[28], payload[29], payload[30], payload[31]]),
        })
    }

    #[cfg(test)]
    mod mem_info_tests {
        use super::*;

        #[test]
        fn mem_info_reply_roundtrips_all_fields_and_errors() {
            let mut payload = [0x55u8; 32];
            let m = MemInfo {
                block_total: 9,
                block_used: 4,
                page_total: 512,
                page_used: 42,
                block_bytes_kib: 2048,
                page_bytes_kib: 4,
                reserved_pages: 98,
                committed_pages: 2188,
                capacity_pages: 7680,
            };
            encode_mem_info_reply(&mut payload, shared::Error::Success, Some(&m));
            assert_eq!(payload[0], CMD_MEM_INFO);
            assert_eq!(decode_mem_info_reply(&payload), Ok(m));

            encode_mem_info_reply(&mut payload, shared::Error::CapDenied, None);
            assert_eq!(decode_mem_info_reply(&payload), Err(shared::Error::CapDenied));

            payload[0] = 0;
            assert_eq!(decode_mem_info_reply(&payload), Err(shared::Error::InvalidArg));
        }
    }

    /// 默认区块映射 VA。
    pub const BLOCK_VA: usize = 0x5000_0000;
    /// 4KiB 页大小。
    pub const PAGE_SIZE: usize = 4096;
    /// perm R|W（数据区块/可写页）。
    pub const PERM_RW: usize = 0x3;
    /// perm R（只读共享数据面/只读页）。
    pub const PERM_R: usize = 0x1;
    /// perm R|X（只读可执行代码页，配合硬件 W^X）。
    pub const PERM_RX: usize = 0x5;
    /// 连续 2MiB 区块池容量（`0x85E0_0000..0x8700_0000`，共 9 × 2MiB = 18 MiB）。
    pub const POOL_SIZE: usize = 9;
}

/// service-ipc-reg 统一键空间、依赖图与类型化服务指令注册协议。
pub mod reg_protocol {
    use crate::schema::{OpcodeSpec, MAX_SCHEMA_OPS};
    use shared::Error;

    pub const CMD_REGISTER: u8 = 1;
    pub const CMD_LOOKUP: u8 = 2;
    pub const CMD_REGISTER_ASM: u8 = 4;
    pub const CMD_DEREG_ASM: u8 = 5;
    pub const CMD_DEREG_PROC: u8 = 6;
    pub const CMD_BIND_DEP: u8 = 7;
    pub const CMD_SHUTDOWN: u8 = 8;
    /// 注册类型化服务指令描述（每消息可携带 1..=2 条 `OpcodeSpec`）。
    pub const CMD_REG_OP: u8 = 9;
    /// 分页查询已注册服务的类型化指令清单。
    pub const CMD_QUERY_SCHEMA: u8 = 10;
    /// 装配器撤回自身在某提供键上的最后一个依赖。
    pub const CMD_UNBIND_DEP: u8 = 11;
    /// K4：由 `PM_PID` 推送实验性（`Experimental`）接口开关策略（`[4..8] = 0 | 1`；非 `PM_PID` 恒返 `CapDenied`）。
    pub const CMD_SET_EXPERIMENTAL: u8 = 12;
    /// ADR-T3：由 `ASM_PID` 变更动态命令视图 `ActionView`（`bind` / `bind-pkg` / `unbind` / `clear`）。
    pub const CMD_ACTION_SET: u8 = 13;
    /// ADR-T3：只读查询动态命令视图 `ActionView`（按动作名或槽位序号）。
    pub const CMD_ACTION_QUERY: u8 = 14;
    /// ADR-T2：查询运行期包实例 `(slot, realm)` 在本 Realm 已绑定的直接依赖集（严禁泄露传递依赖）。
    pub const CMD_QUERY_PKG_DEPS: u8 = 15;
    /// ADR-T8：由 `PM_PID` 预检候选 `ActiveSelection` 的完整依赖可解性（零副作用 dry-run）。
    pub const CMD_VALIDATE_GRAPH: u8 = 16;

    /// 核心基础服务 4 字节标签（小端）。
    pub const NAME_PM: u32 = 0x2020_6D70;  // "pm  "
    pub const NAME_MM: u32 = 0x2020_6D6D;  // "mm  "
    pub const NAME_REG: u32 = 0x2067_6572; // "reg "

    /// 条目类型：进程 provider（随进程生命周期自动注销）。
    pub const KIND_PROC: u32 = 0;
    /// 条目类型：装配器条目 provider（随装配图条目存活）。
    pub const KIND_ASM_ENTRY: u32 = 1;
    /// 每条目依赖者表上限。
    pub const DEP_MAX: usize = 4;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ProviderEntry {
        pub name: u32,
        pub owner: u32,
        pub kind: u32,
        /// `KIND_PROC` 系统服务恒为 `0`（跨 Realm 全局可见）；`KIND_ASM_ENTRY` 绑定所属 Realm（`1..=15`）。
        pub realm: u32,
        pub used: bool,
        pub deps: [u32; DEP_MAX],
        pub dep_count: u32,
        pub schema_ver: u8,
        pub op_count: u8,
        pub ops: [OpcodeSpec; MAX_SCHEMA_OPS],
        pub call_handle: Option<usize>,
    }

    impl ProviderEntry {
        pub const EMPTY: Self = Self {
            name: 0,
            owner: 0,
            kind: 0,
            realm: 0,
            used: false,
            deps: [0; DEP_MAX],
            dep_count: 0,
            schema_ver: 0,
            op_count: 0,
            ops: [OpcodeSpec::EMPTY; MAX_SCHEMA_OPS],
            call_handle: None,
        };

        /// 只有签名和句柄都准备成功后才提交名称及其内容（`KIND_PROC` 作用域为全局 `0`，`KIND_ASM_ENTRY` 默认为 `REALM_DEFAULT`）。
        pub fn update(
            entries: &mut [Self],
            name: u32,
            sender: u32,
            kind: u32,
            apply: impl FnOnce(&mut Self) -> Result<(), Error>,
        ) -> Result<(), Error> {
            let realm = if kind == KIND_PROC {
                0
            } else {
                crate::asm_protocol::REALM_DEFAULT
            };
            Self::update_in_realm(entries, name, realm, sender, kind, apply)
        }

        /// 按 Realm 作用域注册或更新提供者条目：
        /// - `KIND_PROC` 全局唯一（`realm == 0`），不允许覆盖任何非同主体的现有条目；
        /// - `KIND_ASM_ENTRY` 按 `(name, realm)` 隔离，禁止抢占已有 `KIND_PROC` 系统服务键。
        pub fn update_in_realm(
            entries: &mut [Self],
            name: u32,
            realm: u32,
            sender: u32,
            kind: u32,
            apply: impl FnOnce(&mut Self) -> Result<(), Error>,
        ) -> Result<(), Error> {
            if kind == KIND_PROC {
                let index = entries
                    .iter()
                    .position(|e| e.used && e.name == name)
                    .or_else(|| entries.iter().position(|e| !e.used))
                    .ok_or(Error::NoFreeSlot)?;
                let slot = &mut entries[index];
                let mut entry = if slot.used {
                    if (slot.owner, slot.kind) != (sender, KIND_PROC) {
                        return Err(Error::CapDenied);
                    }
                    *slot
                } else {
                    Self {
                        name,
                        owner: sender,
                        kind: KIND_PROC,
                        realm: 0,
                        used: true,
                        ..Self::EMPTY
                    }
                };
                apply(&mut entry)?;
                *slot = entry;
                return Ok(());
            }

            if entries.iter().any(|e| e.used && e.name == name && e.kind == KIND_PROC) {
                return Err(Error::CapDenied);
            }
            let index = entries
                .iter()
                .position(|e| e.used && e.name == name && e.kind == KIND_ASM_ENTRY && e.realm == realm)
                .or_else(|| entries.iter().position(|e| !e.used))
                .ok_or(Error::NoFreeSlot)?;
            let slot = &mut entries[index];
            let mut entry = if slot.used {
                if (slot.owner, slot.kind) != (sender, KIND_ASM_ENTRY) {
                    return Err(Error::CapDenied);
                }
                *slot
            } else {
                Self {
                    name,
                    owner: sender,
                    kind: KIND_ASM_ENTRY,
                    realm,
                    used: true,
                    ..Self::EMPTY
                }
            };
            apply(&mut entry)?;
            *slot = entry;
            Ok(())
        }

        pub fn set_ops(&mut self, specs: &[OpcodeSpec]) -> Result<(), Error> {
            for spec in specs {
                let count = self.op_count as usize;
                let index = match self.ops[..count]
                    .iter()
                    .position(|s| s.opcode == spec.opcode && s.mnem == spec.mnem)
                {
                    Some(index) => index,
                    None if count < self.ops.len() => {
                        self.op_count += 1;
                        count
                    }
                    None => return Err(Error::NoFreeSlot),
                };
                self.ops[index] = *spec;
            }
            let ops = &self.ops[..self.op_count as usize];
            for (i, op) in ops.iter().enumerate().filter(|(_, op)| op.text_callable()) {
                if ops[..i].iter().any(|prev| prev.mnem == op.mnem && prev.text_callable()) {
                    return Err(Error::InvalidArg);
                }
            }
            Ok(())
        }

        pub fn remove_asm(entries: &mut [Self], name: u32, sender: u32) -> Result<(), Error> {
            Self::remove_asm_in_realm(entries, name, crate::asm_protocol::REALM_DEFAULT, sender)
        }

        pub fn remove_asm_in_realm(
            entries: &mut [Self],
            name: u32,
            realm: u32,
            sender: u32,
        ) -> Result<(), Error> {
            if let Some(entry) = entries
                .iter_mut()
                .find(|e| e.used && e.name == name && e.kind == KIND_ASM_ENTRY && e.realm == realm)
            {
                if entry.owner != sender {
                    return Err(Error::CapDenied);
                }
                *entry = Self::EMPTY;
                return Ok(());
            }
            if entries.iter().any(|e| e.used && e.name == name && e.kind == KIND_PROC) {
                return Err(Error::CapDenied);
            }
            Err(Error::NotFound)
        }

        pub fn bind(&mut self, pid: u32) -> Result<(), Error> {
            let count = self.dep_count as usize;
            if !self.deps[..count].contains(&pid) {
                *self.deps.get_mut(count).ok_or(Error::NoFreeSlot)? = pid;
                self.dep_count += 1;
            }
            Ok(())
        }

        pub fn unbind(&mut self, pid: u32) {
            let count = self.dep_count as usize;
            if let Some(i) = self.deps[..count].iter().position(|dep| *dep == pid) {
                self.deps.swap(i, count - 1);
                self.dep_count -= 1;
            }
        }
    }

    #[test]
    fn provider_names_remain_bound_to_their_publisher_and_kind() {
        let mut entries = [ProviderEntry::EMPTY; 1];
        let tag = u32::from_le_bytes(*b"demo");
        ProviderEntry::update(&mut entries, tag, 4, KIND_PROC, |e| {
            e.deps[0] = 8;
            e.dep_count = 1;
            Ok(())
        }).unwrap();
        ProviderEntry::update(&mut entries, tag, 4, KIND_PROC, |_| Ok(())).unwrap();
        assert_eq!(&entries[0].deps[..entries[0].dep_count as usize], &[8]);
        assert_eq!(ProviderEntry::update(&mut entries, tag, 5, KIND_PROC, |_| Ok(())), Err(Error::CapDenied));
        assert_eq!(ProviderEntry::update(&mut entries, tag, 4, KIND_ASM_ENTRY, |_| Ok(())), Err(Error::CapDenied));
        assert_eq!(ProviderEntry::remove_asm(&mut entries, tag, 4), Err(Error::CapDenied));

        let mut entries = [ProviderEntry::EMPTY; 1];
        ProviderEntry::update(&mut entries, tag, 7, KIND_ASM_ENTRY, |_| Ok(())).unwrap();
        assert_eq!(ProviderEntry::remove_asm(&mut entries, tag, 6), Err(Error::CapDenied));
        ProviderEntry::remove_asm(&mut entries, tag, 7).unwrap();
        assert!(ProviderEntry::update(&mut entries, tag, 5, KIND_PROC, |_| Ok(())).is_ok());
    }

    #[test]
    fn realm_scoped_asm_providers_coexist_across_realms_and_never_shadow_proc() {
        let mut entries = [ProviderEntry::EMPTY; 4];
        let sys_tag = u32::from_le_bytes(*b"vfs ");
        let pkg_tag = u32::from_le_bytes(*b"sum ");
        ProviderEntry::update(&mut entries, sys_tag, 6, KIND_PROC, |_| Ok(())).unwrap();
        // No realm may register an ASM key that collides with an active KIND_PROC system service.
        assert_eq!(
            ProviderEntry::update_in_realm(&mut entries, sys_tag, 2, 7, KIND_ASM_ENTRY, |_| Ok(())),
            Err(Error::CapDenied)
        );
        // Same ASM key in realms @1, @2, @3 occupy distinct slots independently.
        for r in [1, 2, 3] {
            ProviderEntry::update_in_realm(&mut entries, pkg_tag, r, 7, KIND_ASM_ENTRY, |_| Ok(()))
                .unwrap();
        }
        assert_eq!(
            entries
                .iter()
                .filter(|e| e.used && e.name == pkg_tag && e.kind == KIND_ASM_ENTRY)
                .count(),
            3
        );
        // Removing realm @2 leaves @1 and @3 intact.
        ProviderEntry::remove_asm_in_realm(&mut entries, pkg_tag, 2, 7).unwrap();
        assert_eq!(
            ProviderEntry::remove_asm_in_realm(&mut entries, pkg_tag, 2, 7),
            Err(Error::NotFound)
        );
        assert!(entries
            .iter()
            .any(|e| e.used && e.name == pkg_tag && e.realm == 1));
        assert!(entries
            .iter()
            .any(|e| e.used && e.name == pkg_tag && e.realm == 3));
    }

    #[test]
    fn rejected_publication_leaves_names_and_signatures_unchanged() {
        use crate::schema::{ARG_INLINE_TAG, ARG_INLINE_U32, RET_U64_PAIR};

        let tag = u32::from_le_bytes(*b"demo");
        let mut entries = [ProviderEntry::EMPTY; 1];
        let read = OpcodeSpec::new(1, ARG_INLINE_U32, RET_U64_PAIR, 0, *b"read");
        let failed = ProviderEntry::update(&mut entries, tag, 4, KIND_PROC, |e| {
            e.set_ops(&[read])?;
            Err(Error::NoFreeSlot) // 无法取得发布者句柄
        });
        assert_eq!(failed, Err(Error::NoFreeSlot));
        assert!(!entries[0].used);

        ProviderEntry::update(&mut entries, tag, 5, KIND_PROC, |e| e.set_ops(&[read])).unwrap();
        let replacement = OpcodeSpec { arg_kind: ARG_INLINE_TAG, ..read };
        let duplicate = OpcodeSpec { opcode: 2, ..read };
        let failed = ProviderEntry::update(&mut entries, tag, 5, KIND_PROC, |e| {
            e.set_ops(&[replacement, duplicate])
        });
        assert_eq!(failed, Err(Error::InvalidArg));
        assert_eq!(&entries[0].ops[..entries[0].op_count as usize], &[read]);
    }
}

/// service-store 内容寻址存储协议。
pub mod store_protocol {
    pub const CMD_GO: u8 = 1;
    pub const CMD_COMMIT: u8 = 2;
    pub const CMD_CHECKOUT: u8 = 3;
    pub const CMD_BRANCH: u8 = 4;
    /// 完整历史输出一个 u32 计数，后跟每条 40B (seq, hash)。
    /// 超过单个 2 MiB 客户端块时回复 ERR_NO_SPACE，计数为零。
    pub const CMD_HISTORY: u8 = 5;
    pub const CMD_SHUTDOWN: u8 = 7;
    pub const CMD_BRANCH_TIP: u8 = 8;
    pub const CMD_COMMIT_FS_ROOT: u8 = 9;
    pub const CMD_FS_ROOT: u8 = 10;
    pub const CMD_CURRENT_BRANCH: u8 = 11;
    /// 包选择使用 shared::Error。读取返回打包 ActiveSelection u64 @8、是否已保存 @16，保存接受 ActiveSelection u64 @8。
    pub const CMD_LOAD_PACKAGES: u8 = 12;
    pub const CMD_SAVE_PACKAGES: u8 = 13;
    /// 创建可检出的无父修订，保持当前分支历史。
    pub const CMD_PUT_DETACHED: u8 = 14;
    /// 列出全部分支名（按字典序换行分隔写入共享块；仅限 VFS_PID）。
    pub const CMD_LIST_BRANCHES: u8 = 15;
    /// 删除指定非受保护分支（仅限 VFS_PID）。
    pub const CMD_DELETE_BRANCH: u8 = 16;
    /// 将分支归档至只读回收站 `trash/<name>`（仅限 VFS_PID）。
    pub const CMD_TRASH_BRANCH: u8 = 17;
    /// 将 `trash/<name>` 恢复为 `<dst>`（仅限 VFS_PID）。
    pub const CMD_RESTORE_TRASH: u8 = 18;
    /// 永久清除 `trash/<name>` 并落盘 `BRANCH_DELETE` 记录（仅限 VFS_PID）。
    pub const CMD_PURGE_TRASH: u8 = 19;
    /// W2：以 `FullCopy` / `SharedBase` / `SeedCopy` 从模板初始化目标分支（仅限 VFS_PID）。
    pub const CMD_INIT_TEMPLATE: u8 = 20;
    /// W3：在当前分支 tip 之上创建新子分支并发布其序列化 `FsTree` 根提交，不推进当前分支（仅限 VFS_PID）。
    pub const CMD_CREATE_BRANCH_ROOT: u8 = 21;
    /// D2：设置路径同步分类标记（`payload[1]=class`，共享块写路径；仅限 VFS_PID）。
    pub const CMD_SET_SYNC_CLASS: u8 = 22;
    /// D2：查询路径生效同步分类（共享块写路径，回复 val0=class；仅限 VFS_PID）。
    pub const CMD_GET_SYNC_CLASS: u8 = 23;
    /// D2：列出全部显式同步标记（`<sync|local-only> <path>\n` 写入共享块，回复 len/count；仅限 VFS_PID）。
    pub const CMD_LIST_SYNC_MARKERS: u8 = 24;
    /// D2：导出过滤后的 BLAKE3 校验 `workspace-archive`（`SOSARC\0\x01`）至共享块（仅限 VFS_PID）。
    pub const CMD_EXPORT_ARCHIVE: u8 = 25;
    /// D2：校验并导入 `workspace-archive`（`SOSARC\0\x01`）至目标分支（仅限 VFS_PID）。
    pub const CMD_IMPORT_ARCHIVE: u8 = 26;
    /// D3：导出相对基线分支的增量 CAS 包（`SOSDLT\0\x01`）至共享块（仅限 VFS_PID）。
    pub const CMD_SYNC_EXPORT_DELTA: u8 = 27;
    /// D3：校验并应用增量 CAS 包（`SOSDLT\0\x01`），发布目标分支或只读 `shadow/<name>`（仅限 VFS_PID）。
    pub const CMD_SYNC_APPLY_DELTA: u8 = 28;
    /// S2：冷重启读取持久化 `SystemPolicy` 与自定义 CAP 模板（仅限 `PM_PID`；`[4..12]=hpa`, `[12..16]=data_off`, `[16..20]=max_len`，回复 val0=bytes_len，0=尚未落盘）。
    pub const CMD_LOAD_POLICY: u8 = 29;
    /// S2：原子落盘 `SystemPolicy` 与自定义 CAP 模板（仅限 `PM_PID`；`[4..12]=hpa`, `[12..16]=data_off`, `[16..20]=bytes_len`）。
    pub const CMD_SAVE_POLICY: u8 = 30;
    /// D3 跨 VM 增量同步：构建分支 `SyncAdvertisement` 紧凑线编码（仅限 `VFS_PID`；回复 val0=bytes_len, val1=excluded_files）。
    pub const CMD_SYNC_ADV_BUILD: u8 = 31;
    /// D3 跨 VM 增量同步：对比远端 `SyncAdvertisement` 与本机 CAS 构建缺失 `WantList`（仅限 `VFS_PID`；回复 val0=bytes_len, val1=missing_count）。
    pub const CMD_SYNC_WANT_BUILD: u8 = 32;
    /// D3 跨 VM 增量同步：按对端 `WantList` 仅编码缺失 CAS 对象为 `SOSDLT\0\x01`（仅限 `VFS_PID`；回复 val0=bytes_len, val1=wanted_objects）。
    pub const CMD_SYNC_DELTA_FROM_WANT: u8 = 33;
    /// Mark-and-Sweep CAS 垃圾回收与崩溃安全双区压缩（仅限 `VFS_PID`）。
    /// 回复 32B：`[0]=cmd, [4..8]=err, [8..32]=6×u32 LE`（见 [`GcCompactInfo`]）。
    pub const CMD_GC_COMPACT: u8 = 34;
    /// 查询 Lore 卷动态容量与双区使用率（先调用 `sync_volume_capacity`，仅限 `VFS_PID`）。
    /// 回复 32B：`[0]=cmd, [4..8]=err, [8..32]=6×u32 LE`（见 [`VolumeUsageInfo`]）。
    pub const CMD_VOLUME_USAGE: u8 = 35;
    /// ADR-T8：读取待下次启动生效的 `NextBootBlueprint`（`SBP\x01`，仅限 `PM_PID`；`val0=bytes_len`，`0` 表示无待生效蓝图）。
    pub const CMD_LOAD_BLUEPRINT: u8 = 36;
    /// ADR-T8：原子落盘或清除（`bytes_len == 0`）待下次启动生效的 `NextBootBlueprint`（仅限 `PM_PID`）。
    pub const CMD_SAVE_BLUEPRINT: u8 = 37;
    /// E3 `oci-erofs -> Lore CAS`：按域分离 BLAKE3 写入裸簇（`KIND_CHUNK`，`<= 65536 B`，仅限 `VFS_PID`；`io_off` 回写 32B `Hash`，`val0 = inserted_new`）。
    pub const CMD_PUT_RAW_CHUNK: u8 = 38;
    /// E3 `oci-erofs -> Lore CAS`：按 32B `Hash` 读取裸簇（`KIND_CHUNK`，需 `CAP_STORE_READ`；`val0 = bytes_len`）。
    pub const CMD_GET_RAW_CHUNK: u8 = 39;
    /// 在线可写 `Lore CAS` 动态包安装并持久化（仅限 `ASM_PID`；写入 `DynPkgInstallHeader + payload`，回复 `val0 = slot`, `val1 = payload_len`）。
    pub const CMD_DYN_PKG_INSTALL: u8 = 40;
    /// 在线可写 `Lore CAS` 动态包卸载并持久化（仅限 `ASM_PID`；`payload[1] = slot_offset`）。
    pub const CMD_DYN_PKG_REMOVE: u8 = 41;
    /// 纯 32B 内联 IPC 查询在线动态包表（零 2 MiB 块映射，供 `PM_PID | IP_PID | VFS_PID | ASM_PID` 调用；`payload[1]=0xFF` 查活跃位图，否则查 `(slot_offset, part)` 24B 切片）。
    pub const CMD_DYN_PKG_QUERY: u8 = 42;
    /// 原子晋升或修改动态包准入标志位并持久化（仅限 `ASM_PID`；`payload[1]=slot_offset`, `payload[2]=flags`）。
    pub const CMD_DYN_PKG_SET_FLAGS: u8 = 43;

    /// `CMD_GC_COMPACT` 紧凑 24B 统计载荷（打包于 32B IPC 消息 `[8..32]`）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct GcCompactInfo {
        pub reclaimed_objects: u32,
        pub reclaimed_bytes: u32,
        pub sectors_before: u32,
        pub sectors_after: u32,
        pub live_objects: u32,
        pub active_arena: u32,
    }

    /// `CMD_VOLUME_USAGE` 紧凑 24B 卷容量与双区状态载荷（打包于 32B IPC 消息 `[8..32]`）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct VolumeUsageInfo {
        pub used_sectors: u32,
        pub arena_sectors: u32,
        pub total_sectors: u32,
        pub live_objects: u32,
        pub total_objects: u32,
        pub active_arena: u32,
    }

    pub fn encode_gc_compact_reply(
        payload: &mut [u8; 32],
        cmd: u8,
        err: u32,
        info: Option<&GcCompactInfo>,
    ) {
        *payload = [0u8; 32];
        payload[0] = cmd;
        payload[4..8].copy_from_slice(&err.to_le_bytes());
        if let Some(g) = info {
            payload[8..12].copy_from_slice(&g.reclaimed_objects.to_le_bytes());
            payload[12..16].copy_from_slice(&g.reclaimed_bytes.to_le_bytes());
            payload[16..20].copy_from_slice(&g.sectors_before.to_le_bytes());
            payload[20..24].copy_from_slice(&g.sectors_after.to_le_bytes());
            payload[24..28].copy_from_slice(&g.live_objects.to_le_bytes());
            payload[28..32].copy_from_slice(&g.active_arena.to_le_bytes());
        }
    }

    pub fn decode_gc_compact_reply(
        payload: &[u8; 32],
        expected_cmd: u8,
    ) -> Result<GcCompactInfo, u32> {
        if payload[0] != expected_cmd {
            return Err(ERR_INVALID_ARG);
        }
        let err = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
        if err != ERR_SUCCESS {
            return Err(err);
        }
        Ok(GcCompactInfo {
            reclaimed_objects: u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]),
            reclaimed_bytes: u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]),
            sectors_before: u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]),
            sectors_after: u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]),
            live_objects: u32::from_le_bytes([payload[24], payload[25], payload[26], payload[27]]),
            active_arena: u32::from_le_bytes([payload[28], payload[29], payload[30], payload[31]]),
        })
    }

    pub fn encode_volume_usage_reply(
        payload: &mut [u8; 32],
        cmd: u8,
        err: u32,
        info: Option<&VolumeUsageInfo>,
    ) {
        *payload = [0u8; 32];
        payload[0] = cmd;
        payload[4..8].copy_from_slice(&err.to_le_bytes());
        if let Some(v) = info {
            payload[8..12].copy_from_slice(&v.used_sectors.to_le_bytes());
            payload[12..16].copy_from_slice(&v.arena_sectors.to_le_bytes());
            payload[16..20].copy_from_slice(&v.total_sectors.to_le_bytes());
            payload[20..24].copy_from_slice(&v.live_objects.to_le_bytes());
            payload[24..28].copy_from_slice(&v.total_objects.to_le_bytes());
            payload[28..32].copy_from_slice(&v.active_arena.to_le_bytes());
        }
    }

    pub fn decode_volume_usage_reply(
        payload: &[u8; 32],
        expected_cmd: u8,
    ) -> Result<VolumeUsageInfo, u32> {
        if payload[0] != expected_cmd {
            return Err(ERR_INVALID_ARG);
        }
        let err = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
        if err != ERR_SUCCESS {
            return Err(err);
        }
        Ok(VolumeUsageInfo {
            used_sectors: u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]),
            arena_sectors: u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]),
            total_sectors: u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]),
            live_objects: u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]),
            total_objects: u32::from_le_bytes([payload[24], payload[25], payload[26], payload[27]]),
            active_arena: u32::from_le_bytes([payload[28], payload[29], payload[30], payload[31]]),
        })
    }

    #[cfg(test)]
    mod gc_volume_reply_tests {
        use super::*;

        #[test]
        fn gc_compact_and_volume_usage_replies_roundtrip_all_fields() {
            let mut payload = [0xAAu8; 32];
            let gc = GcCompactInfo {
                reclaimed_objects: 19,
                reclaimed_bytes: 12_345,
                sectors_before: 420,
                sectors_after: 180,
                live_objects: 64,
                active_arena: 1,
            };
            encode_gc_compact_reply(&mut payload, CMD_GC_COMPACT, ERR_SUCCESS, Some(&gc));
            assert_eq!(decode_gc_compact_reply(&payload, CMD_GC_COMPACT), Ok(gc));
            encode_gc_compact_reply(&mut payload, CMD_GC_COMPACT, ERR_CAP_DENIED, None);
            assert_eq!(
                decode_gc_compact_reply(&payload, CMD_GC_COMPACT),
                Err(ERR_CAP_DENIED)
            );
            assert_eq!(decode_gc_compact_reply(&payload, 0), Err(ERR_INVALID_ARG));

            let vol = VolumeUsageInfo {
                used_sectors: 180,
                arena_sectors: 49_151,
                total_sectors: 98_304,
                live_objects: 64,
                total_objects: 64,
                active_arena: 1,
            };
            encode_volume_usage_reply(&mut payload, CMD_VOLUME_USAGE, ERR_SUCCESS, Some(&vol));
            assert_eq!(decode_volume_usage_reply(&payload, CMD_VOLUME_USAGE), Ok(vol));
            encode_volume_usage_reply(&mut payload, CMD_VOLUME_USAGE, ERR_CAP_DENIED, None);
            assert_eq!(
                decode_volume_usage_reply(&payload, CMD_VOLUME_USAGE),
                Err(ERR_CAP_DENIED)
            );
            assert_eq!(decode_volume_usage_reply(&payload, 0), Err(ERR_INVALID_ARG));
        }
    }

    pub const INIT_MODE_FULL_COPY: u32 = 0;
    pub const INIT_MODE_SHARED_BASE: u32 = 1;
    pub const INIT_MODE_SEED_COPY: u32 = 2;

    pub const BRANCH_CREATE: u32 = 1;
    pub const BRANCH_SWITCH: u32 = 2;

    pub const MAGIC_GO: u32 = 0xE2B0_0001;
    pub const MAGIC_STORE_READY: u32 = 0xE2B0_0002;
    pub const MAGIC_GO_F1: u32 = 0xF1A0_0001;
    pub const MAGIC_PREP_READY: u32 = 0xF1A0_0003;

    /// service-store 固定 PID（PM 首个创建的系统服务）。
    pub const ST_PID: usize = 4;
    /// service-assembler 固定 PID。
    pub const ASM_PID: usize = 7;

    /// service-store 镜像 GPA。
    pub const STORE_HPA: usize = 0x85A0_0000;
    /// service-assembler 镜像 GPA。
    pub const ASM_HPA: usize = 0x85C0_0000;

    /// service-store 注册名（`"stor"` LE）。
    pub const NAME_STOR: u32 = 0x726F_7473;
    /// 2MiB 块大小与统一进程链接 VA。
    pub const MEGAPAGE: usize = 0x20_0000;
    pub const IMAGE_VA: usize = 0x4000_0000;

    /// Store 与 blk 专用的扇区交换页，由 PM 在启动时映射。
    pub const STORE_SECTOR_VA: usize = 0x5000_0000;
    /// 客户端共享区块在 store 侧的瞬时映射 VA。
    pub const SCRATCH_VA: usize = 0x5060_0000;

    pub const ERR_SUCCESS: u32 = 0;
    pub const ERR_REVISION_NOT_FOUND: u32 = 1;
    pub const ERR_BRANCH_NOT_FOUND: u32 = 2;
    pub const ERR_BRANCH_EXISTS: u32 = 3;
    pub const ERR_BRANCH_TIP_EMPTY: u32 = 4;
    pub const ERR_OBJECT_NOT_FOUND: u32 = 5;
    pub const ERR_HASH_MISMATCH: u32 = 6;
    pub const ERR_MALFORMED_OBJECT: u32 = 7;
    pub const ERR_BACKEND: u32 = 8;
    pub const ERR_INVALID_ARG: u32 = 9;
    pub const ERR_CAP_DENIED: u32 = 10;
    pub const ERR_CAP_EXPIRED: u32 = 11;
    pub const ERR_NO_SPACE: u32 = 12;
}

/// service-assembler 协议与包/装配图格式（Task F1，D39/D38/D42）。
///
/// 包格式（D39：peer-dependency 语义——依赖由环境供给而非打包自带）：
///   包描述符 = （d 依赖键表、p 提供键表、内容 revision 指向 service-store
///   对象），描述符本身经 store commit 成为内容寻址对象（包 revision）。
///   内容 revision = 包代码/载荷的 store 对象（POC 为标记 blob，装配时
///   检出校验存在性即内容可达证据）。
/// 装配图（D39）：实例化决策（装哪些包/版本/隔离域）——条目树 =
///   （条目名 4B 标签、包 revision 32B、realm u32）；图本身为 store 对象
///   （图 revision = commit）。版本键 = workspace 级 realm（D38：F1 单
///   realm，键模型预留 realm 参数常量 REALM_DEFAULT）。
///
/// 布局（写进装配器内容区块，逐字节小端；offset 常量与场景代码互指）：
/// - 包描述符：|magic u32|d_count u32|d keys u32×4|p_count u32|p keys
///   u32×4|code_len u32|code_rev 32B|（PKG_TOTAL = 80B）。
/// - 装配图：|magic u32|entry_count u32|entries（name u32 + pkg_rev 32B
///   + realm u32）×4|（GRAPH_TOTAL = 8 + 40×4 = 168B）。
pub mod asm_protocol {
    /// 已装配预装包。回复 [8..16] 为打包后的 `ActiveSelection` `u64` LE（4×16b `(realm, slot+1)`）。
    pub const CMD_ACTIVE_PACKAGES: u8 = 0xAD;
    /// Shell → ASM。工作块 HPA 在 [4..12]，图字节数在 [12..16]，正文使用 DATA_OFF。
    pub const CMD_PKG_LIST: u8 = 0xAE;
    pub const CMD_PKG_APPLY: u8 = 0xAF;
    /// ASM → REG。初始图容许部分装配；在线提交必须完整满足 [8..16] 中的目标 `ActiveSelection` `u64`。
    pub const CMD_BOOT_GRAPH: u8 = 0xB0;
    pub const CMD_APPLY_GRAPH: u8 = 0xB1;
    /// Shell → ASM。将当前工作区已装配的多版本环境导出为规范图快照至 DATA_OFF，回复 [8..12]=字节数。
    pub const CMD_PKG_EXPORT: u8 = 0xB2;
    /// Shell → ASM（ADR-T3）。管理 `/bin/<action>` 动态命令视图（`bind` / `bind-pkg` / `unbind` / `clear`）。
    pub const CMD_PKG_ACTION: u8 = 0xB3;
    /// Shell → ASM：从 VFS 可执行文件在线安装并持久化 `Lore CAS` 动态包（`DATA_OFF` = `DynPkgInstallHeader + vfs_path`）。
    pub const CMD_PKG_INSTALL: u8 = 0xB4;
    /// Shell → ASM：卸载未处于活动装配态的在线 `Lore CAS` 动态包（`DATA_OFF` = `[source/]name[@version]`）。
    pub const CMD_PKG_UNINSTALL: u8 = 0xB5;
    /// Shell → ASM（E3-S4）：在一次性硬件隔离检疫沙盒 Workspace 中试跑动态包，生成 S3 行为审计报告并在零违例通过时原子晋升为 `[dyn,verified]`。
    pub const CMD_PKG_VERIFY: u8 = 0xB6;
    /// 包描述符魔数。
    pub const PKG_MAGIC: u32 = 0xF1A0_5001;
    /// 代码内容对象魔数（内容 revision 指向的 store 对象首 4 字节）。
    pub const CODE_MAGIC: u32 = 0xC0DE_F001;
    /// 装配图魔数。
    pub const GRAPH_MAGIC: u32 = 0xF1A0_6001;
    /// 默认主 Realm（`@1`），及有效 Realm 上界（`1..=15`）。
    pub const REALM_DEFAULT: u32 = 1;
    pub const MAX_REALM: u32 = 15;
    /// 条目/键上限（F1 场景规模：4 条目、每包 ≤4 d/p 键）。
    pub const MAX_ENTRIES: usize = 4;
    pub const MAX_KEYS: usize = 4;
    /// 包描述符布局 offset。
    pub const PKG_OFF_MAGIC: usize = 0;
    pub const PKG_OFF_D_COUNT: usize = 4;
    pub const PKG_OFF_D_KEYS: usize = 8;
    pub const PKG_OFF_P_COUNT: usize = 24;
    pub const PKG_OFF_P_KEYS: usize = 28;
    pub const PKG_OFF_CODE_LEN: usize = 44;
    pub const PKG_OFF_CODE_REV: usize = 48;
    /// 包描述符总长（80B）。
    pub const PKG_TOTAL: usize = 80;
    /// 装配图布局 offset。
    pub const GRAPH_OFF_MAGIC: usize = 0;
    pub const GRAPH_OFF_COUNT: usize = 4;
    pub const GRAPH_OFF_ENTRIES: usize = 8;
    /// 单条目 = name u32 + pkg_rev 32B + realm u32。
    pub const GRAPH_ENTRY_SIZE: usize = 40;
    /// 装配图总长（8 + 40×4 = 168B）。
    pub const GRAPH_TOTAL: usize = 168;
    /// F1 场景键标签（u32 = 4 字节标签的 LE 字节序；如 KEY_LIB = "lib "）。
    pub const KEY_LIB: u32 = 0x2062_696C; // "lib "
    pub const KEY_APP: u32 = 0x2070_7061; // "app "
    pub const KEY_CLI: u32 = 0x2069_6C63; // "cli "
    pub const KEY_BADK: u32 = 0x7064_6162; // "badp"（L-Raise 失败包条目）
    pub const KEY_MISS: u32 = 0x7373_696D; // "miss"

    /// `QuarantineReport` 线格式魔数与固定长度（32B）。
    pub const QBOX_REPORT_MAGIC: [u8; 4] = *b"QBRP";
    pub const QBOX_REPORT_WIRE_LEN: usize = 32;

    /// 原生检疫沙盒裁决码。
    pub const QBOX_VERDICT_PASS: u8 = 0;
    pub const QBOX_VERDICT_EXIT_NONZERO: u8 = 1;
    pub const QBOX_VERDICT_FAULT: u8 = 2;
    pub const QBOX_VERDICT_TIMEOUT: u8 = 3;
    pub const QBOX_VERDICT_CAP_DENIED: u8 = 4;
    pub const QBOX_VERDICT_LOAD_ERR: u8 = 5;

    /// E3-S4 原生检疫沙盒试跑审计与法医遥测报告（32B 小端编码）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct QuarantineReport {
        pub verdict: u8,
        pub carrier: u8,
        pub sandbox_ws: u8,
        /// bit 0 = `WS_OP_DESTROY` 已确认回收 64 MiB HPA；bit 1 = 已由 `[dyn,quarantine]` 原子晋升为 `[dyn,verified]`。
        pub status_bits: u8,
        pub exit_code: u32,
        pub cap_checks: u16,
        pub cap_denials: u16,
        pub page_faults: u16,
        pub fault_cause: u16,
        pub syscalls: u32,
        pub ipc_sent: u32,
        pub elapsed_ms: u32,
    }

    impl QuarantineReport {
        pub const FLAG_DESTROYED: u8 = 1 << 0;
        pub const FLAG_PROMOTED: u8 = 1 << 1;

        #[inline]
        pub const fn is_pass(&self) -> bool {
            self.verdict == QBOX_VERDICT_PASS
        }

        #[inline]
        pub const fn destroyed(&self) -> bool {
            (self.status_bits & Self::FLAG_DESTROYED) != 0
        }

        #[inline]
        pub const fn promoted(&self) -> bool {
            (self.status_bits & Self::FLAG_PROMOTED) != 0
        }

        pub const fn verdict_str(&self) -> &'static str {
            match self.verdict {
                QBOX_VERDICT_PASS => "PASS",
                QBOX_VERDICT_EXIT_NONZERO => "exit_nonzero",
                QBOX_VERDICT_FAULT => "fault",
                QBOX_VERDICT_TIMEOUT => "timeout",
                QBOX_VERDICT_CAP_DENIED => "cap_denied",
                _ => "load_error",
            }
        }

        pub fn encode(&self) -> [u8; QBOX_REPORT_WIRE_LEN] {
            let mut out = [0u8; QBOX_REPORT_WIRE_LEN];
            out[0..4].copy_from_slice(&QBOX_REPORT_MAGIC);
            out[4] = self.verdict;
            out[5] = self.carrier;
            out[6] = self.sandbox_ws;
            out[7] = self.status_bits;
            out[8..12].copy_from_slice(&self.exit_code.to_le_bytes());
            out[12..14].copy_from_slice(&self.cap_checks.to_le_bytes());
            out[14..16].copy_from_slice(&self.cap_denials.to_le_bytes());
            out[16..18].copy_from_slice(&self.page_faults.to_le_bytes());
            out[18..20].copy_from_slice(&self.fault_cause.to_le_bytes());
            out[20..24].copy_from_slice(&self.syscalls.to_le_bytes());
            out[24..28].copy_from_slice(&self.ipc_sent.to_le_bytes());
            out[28..32].copy_from_slice(&self.elapsed_ms.to_le_bytes());
            out
        }

        pub fn decode(raw: &[u8]) -> Option<Self> {
            if raw.len() < QBOX_REPORT_WIRE_LEN || raw[0..4] != QBOX_REPORT_MAGIC {
                return None;
            }
            Some(Self {
                verdict: raw[4],
                carrier: raw[5],
                sandbox_ws: raw[6],
                status_bits: raw[7],
                exit_code: u32::from_le_bytes(raw[8..12].try_into().ok()?),
                cap_checks: u16::from_le_bytes(raw[12..14].try_into().ok()?),
                cap_denials: u16::from_le_bytes(raw[14..16].try_into().ok()?),
                page_faults: u16::from_le_bytes(raw[16..18].try_into().ok()?),
                fault_cause: u16::from_le_bytes(raw[18..20].try_into().ok()?),
                syscalls: u32::from_le_bytes(raw[20..24].try_into().ok()?),
                ipc_sent: u32::from_le_bytes(raw[24..28].try_into().ok()?),
                elapsed_ms: u32::from_le_bytes(raw[28..32].try_into().ok()?),
            })
        }
    }

    /// 计算检疫沙盒通道帧的 64-bit 域分离 BLAKE3 MAC，防止沙盒内非特权候选进程直接调用
    /// `WS_OP_CHAN_SEND` 伪造 `QBOX_LAUNCH` / `QBOX_RES` 报告。
    pub fn compute_qbox_mac(trial_key: &[u8; 16], tag: &[u8], payload: &[u8]) -> [u8; 8] {
        let mut h = blake3::Hasher::new();
        h.update(b"SOS-QBOX-CHAN-MAC-V1\0");
        h.update(trial_key);
        h.update(tag);
        h.update(payload);
        let full = h.finalize();
        let mut out = [0u8; 8];
        out.copy_from_slice(&full.as_bytes()[..8]);
        out
    }
}

/// service-exec WASM 双轨执行器协议常量。
pub mod exec_protocol {
    /// service-exec 默认槽位（按需启动时分配，不强绑固定槽）。
    pub const EXEC_PID: usize = 10;
    /// 执行器平铺二进制在共享只读包缓存区的 GPA/VA（`0x8900_0000 + 0x20_0000`）。
    pub const EXEC_CACHE_HPA: usize = 0x8920_0000;
    /// WASM 模块在共享只读包缓存区的 VA（`0x8900_0000 + 0x40_0000`）。
    pub const MODULE_CACHE_VA: usize = 0x8940_0000;
    /// 示例 WASM 模块字节长度（与 `wasm.rs` 单测 fixture 一致）。
    pub const MODULE_LEN: usize = 131;
    /// 执行器可写状态块 VA（栈 + 解释器值栈 + 64KiB 线性内存）。
    pub const EXEC_W_VA: usize = 0x4040_0000;
    pub const EXEC_STACK_TOP: usize = EXEC_W_VA + 0x4000;
    pub const EXEC_VALUE_STACK_VA: usize = EXEC_W_VA + 0x4000;
    pub const EXEC_LINEAR_MEM_VA: usize = EXEC_W_VA + 0x8000;
    /// 按需装载任意 VFS `.wasm` 模块时在 `EXEC_W_VA` 内的模块缓冲偏移（上限 64KiB）。
    pub const EXEC_MODULE_OFF: usize = 0x2_0000;
    pub const EXEC_MODULE_MAX: usize = 0x1_0000;
    /// A4 WASI Preview 1 打开文件暂存区虚拟地址（位于 `stdout::WASM_BLOCK_OFF` 之后、`stdin::BLOCK_OFF` 之前，64KiB 槽）。
    pub const EXEC_WASI_SCRATCH_VA: usize = EXEC_W_VA + 0x4_0000;
    /// 解析后的 `wasm::Module` 元数据虚拟地址（置于 `EXEC_W_VA` 可写块，避免占用执行器 16KiB 栈）。
    pub const EXEC_PARSED_MODULE_VA: usize = EXEC_W_VA + 0x5_0000;
    pub const EXEC_W_VA_PM: usize = 0x5060_0000;
    pub const GO_MAGIC: u32 = 0x4900_0001;
    pub const RESULT_MAGIC: u32 = 0x4900_0002;
    /// RESULT 的 payload[4..8] 报告解释器阶段；应用退出码在 CMD_EXIT_REQUEST 中。
    pub const RESULT_OK: u32 = 0;
    pub const RESULT_LOAD_ERROR: u32 = 1;
    pub const RESULT_EXEC_ERROR: u32 = 2;
    pub const EXPECTED_INSTRUCTIONS: u64 = 74;
    pub const EXPECTED_PRINTS: u32 = 6;
}

/// 交互 Shell 与包启动/命令行 ABI 协议常量。
pub mod shell_protocol {
    /// 共享只读包缓存首槽，含交互 Workspace A、B 的初始化脚本。
    pub const WORKSPACE_INIT_VA: usize = 0x8900_0000;

    /// 两个小端 u32 长度之后是 A、B 的脚本正文。零长度表示未配置。
    pub fn workspace_init(image: &[u8], id: usize) -> Option<&[u8]> {
        let (a, rest) = image.split_first_chunk::<4>()?;
        let (b, data) = rest.split_first_chunk::<4>()?;
        let a = u32::from_le_bytes(*a) as usize;
        let b = u32::from_le_bytes(*b) as usize;
        if a.max(b) > super::vfs_protocol::FS_CONTENT_MAX {
            return None;
        }
        let (first, second) = data.get(..a + b)?.split_at(a);
        match id {
            0 => Some(first),
            1 => Some(second),
            _ => None,
        }
    }

    #[test]
    fn workspace_init_selects_each_script_and_ignores_slot_padding() {
        let image = b"\x02\0\0\0\x03\0\0\0abXYZ\0\0";
        assert_eq!(workspace_init(image, 0), Some(&b"ab"[..]));
        assert_eq!(workspace_init(image, 1), Some(&b"XYZ"[..]));
        assert_eq!(workspace_init(image, 2), None);
        assert_eq!(workspace_init(&[0; 8], 0), Some(&b""[..]));
        assert_eq!(workspace_init(&[0; 8], 1), Some(&b""[..]));
        let only_b = b"\0\0\0\0\x01\0\0\0b";
        assert_eq!(workspace_init(only_b, 0), Some(&b""[..]));
        assert_eq!(workspace_init(only_b, 1), Some(&b"b"[..]));
        for cut in 0..13 {
            assert_eq!(workspace_init(&image[..cut], 0), None);
            assert_eq!(workspace_init(&image[..cut], 1), None);
        }
    }

    #[test]
    fn workspace_init_bounds_each_length() {
        use super::vfs_protocol::FS_CONTENT_MAX;

        let mut image = [0; 8 + 2 * FS_CONTENT_MAX];
        let max = FS_CONTENT_MAX as u32;
        image[..4].copy_from_slice(&max.to_le_bytes());
        image[4..8].copy_from_slice(&max.to_le_bytes());
        for id in 0..=1 {
            assert_eq!(workspace_init(&image, id).unwrap().len(), FS_CONTENT_MAX);
        }
        let oversized = (max + 1).to_le_bytes();
        image[..4].copy_from_slice(&oversized);
        image[4..8].fill(0);
        assert_eq!(workspace_init(&image, 1), None);
        image[..4].fill(0);
        image[4..8].copy_from_slice(&oversized);
        assert_eq!(workspace_init(&image, 0), None);
    }

    /// `/bin/shell` 常驻交互 REPL 进程的固定 PID（紧随常驻系统服务 `1..=8` 之后）。
    pub const SHELL_PID: usize = 9;
    /// `hello` 包镜像在共享只读包缓存区的 VA（`0x8900_0000 + 0x80_0000`）。
    pub const HELLO_CACHE_VA: usize = 0x8980_0000;
    /// `hello` 包提交长度（32KiB 上限）。
    pub const HELLO_LEN: usize = 0x8000;
    /// 故障隔离演示包内容长度（64 字节全 0 = 非法指令 `unimp`）。
    pub const CRASH_LEN: usize = 64;

    /// pm 命令：ps（列出活动进程清单）。
    pub const CMD_PS: u8 = 8;
    /// pm 命令：run。回复 [4..8] 为启动错误，[8..16] 为 PID；
    /// 双轨目标在结束后回复，[16..20] 为前台退出状态。
    pub const CMD_RUN: u8 = 9;
    /// assembler 命令：launch（检出包内容并创建进程）。
    pub const CMD_LAUNCH: u8 = 0x4A;

    /// `run <target>` 支持的包标签（4 字节小端）。
    pub const APP_HELLO: u32 = 0x6C6C_6568; // "hell"
    pub const APP_CRASH: u32 = 0x7361_7263; // "cras"
    pub const APP_WASM: u32 = 0x6D73_6177;  // "wasm"
    pub const APP_NET: u32 = 0x2074_656E;   // "net "
    /// 透明双轨文件执行目标：按 VFS 路径读取首部魔数自动派发至 RISC-V ELF/PIE 轨或 WASM 轨。
    pub const APP_PATH: u32 = 0x6874_6170;  // "path"

    pub const WHICH_HELLO: u8 = 0;
    pub const WHICH_CRASH: u8 = 1;

    /// 应用镜像块内 argv 区偏移（`VA = 0x4001_F000`，与 `crates/apps` 一致）。
    pub const ARGV_OFF: usize = 0x1_F000;
    pub const ARGV_MAX: usize = shared::startup::ARGV_SIZE;
    pub const ARGC_MAX: usize = shared::startup::ARG_COUNT_MAX;

    /// shell/命令块内转发 argv 字节区偏移。
    pub const SHELL_ARGV_OFF: usize = 0x1_C000;
    pub const SHELL_ARGV_MAX: usize = 1024;

    /// 当前会话工作目录镜像槽偏移（ADR-T6：`[0..4]=len u32 LE, [4..132]=cwd bytes`，供新派生子 Shell 继承初始 `cwd`）。
    pub const SHELL_CWD_OFF: usize = 0x13F00;
    pub const SHELL_CWD_SLOT_SIZE: usize = 132;

    /// 最近一次子命令退出码在 shell 块内的偏移。
    pub const LAST_STATUS_OFF: usize = 0x13FF8;
    pub const LAST_STATUS_FAULT: u32 = 255;

    /// 环境变量与管道捕获区偏移。
    pub const ENV_OFF: usize = 0x2_0000;
    pub const ENV_MAX: usize = shared::startup::ENV_SIZE;
    pub const STDOUT_OFF: usize = 0x2_2000;
    pub const STDOUT_MAX: usize = shared::stdout::CAPACITY;
    pub const PIPE_BUF_OFF: usize = 0x2_4000;
    pub const EXEC_FLAG_CAPTURE: u32 = shared::stdout::CAPTURE;

    /// Shell 镜像块内的脚本快照窗口，位于网络收发缓冲之后。
    pub const SCRIPT_OFF: usize = 0x4_0000;
    pub const SCRIPT_DEPTH_MAX: usize = 4;

    pub fn script_offset(depth: usize) -> Option<usize> {
        (depth < SCRIPT_DEPTH_MAX)
            .then(|| SCRIPT_OFF + depth * super::vfs_protocol::FS_CONTENT_MAX)
    }

    #[cfg(test)]
    #[test]
    fn script_windows_fit_the_shell_block_and_reject_excess_depth() {
        let mut end = SCRIPT_OFF;
        for depth in 0..SCRIPT_DEPTH_MAX {
            assert_eq!(script_offset(depth), Some(end));
            end += super::vfs_protocol::FS_CONTENT_MAX;
        }
        assert!(end <= shared::stdin::BLOCK_OFF);
        assert_eq!(shared::stdin::CAPACITY, super::vfs_protocol::FS_CONTENT_MAX);
        assert!(shared::stdin::BLOCK_OFF + shared::stdin::CAPACITY <= super::store_protocol::MEGAPAGE);
        assert_eq!(script_offset(SCRIPT_DEPTH_MAX), None);
        assert_eq!(script_offset(usize::MAX), None);
    }

    pub const SHELL_W_VA: usize = 0x4040_0000;
    pub const SHELL_STACK_TOP: usize = SHELL_W_VA + 0xC000;
    pub const SHELL_W_VA_PM: usize = 0x5060_0000;
    /// PM 映射各 `ShellSession` 2MiB 工作块的互不重叠 VA 基址（槽 `s` -> `0x5400_0000 + s * 0x20_0000`）。
    pub const SHELL_SESS_W_VA_PM_BASE: usize = 0x5400_0000;
    /// PM 映射各 `ShellSession` WASM/J-track 执行块的互不重叠 VA 基址（槽 `s` -> `0x5480_0000 + s * 0x20_0000`）。
    pub const SHELL_SESS_EXEC_VA_PM_BASE: usize = 0x5480_0000;
    pub const APP_VA_PM: usize = 0x5080_0000;
    pub const APP_VA_ASM: usize = 0x5060_0000;
}

/// `/bin` 命令协议与运行时布局。只读发行镜像按 [`bin_protocol::BIN_APPS`]
/// 的顺序保存命令。Shell 将找到的完整路径交给 PM。仅封存工具走平铺镜像链：
/// pm CMD_EXEC → j_mm_alloc 镜像块 → vfs READ（镜像块 =
/// 客户端区块，内容落 DATA_OFF——vfs 既有语义；pm 拷贝至块 offset 0 =
/// 链接 VA 0x40000000 起点）→ argv 写入镜像块 ARGV_OFF（M1
/// write_argv_block）→ j_mm_alloc W 块（vfs 客户端数据面）→ 先分配后
/// 创建 → process_create(镜像块) → map_block(app, 0x40400000, W块, RW)
/// → cap grant FS_READ|FS_WRITE → watch → GO → 回复 pid → shell 前台
/// 探针等待退出。命令退出 = apps::cmd exit_protocol → pm 退出协议 →
/// 两区块归还（j_app_freed 扩展）；崩溃 = F1b 死亡记录 → pm 失效 +
/// 区块回收 + shell 继续。区块账：NORMAL 稳态 6/8 → exec 峰值 8/8
/// （镜像+W）→ 退出回 6/8；`run <app>` 的 app 区块复用 /bin/run 的
/// W 块（行级核算见 service_pm handle_exec/handle_run 注释）。
pub mod bin_protocol {
    /// Shell → PM 前台执行。[2..4] 是输入快照长度 u16。路径位于 Shell 共享块 PATH_OFF，长度为 [4..8]。
    /// [8..12]/[12..16] 为 argv 长度/偏移，[16..20]/[20..24] 为环境长度/偏移，
    /// [24..28] 为执行标志，[28..32] 为当前脚本深度（交互命令为零）。
    /// 回复 [4..8] 为错误码，[8..16] 为 PID。成功且 PID 为零表示脚本已交付，
    /// [16..20] 为对应深度窗口中的字节数，空脚本长度为零。
    pub const CMD_EXEC: u8 = 10;
    /// pm → 命令 app 的 go 魔数（payload[0..4]；[4..12]=W 块 HPA u64 LE
    /// ——vfs/blk 数据面参数 + /bin/run 的 CMD_RUN argv 源）。
    pub const EXEC_GO_MAGIC: u32 = 0x4E00_0001;
    /// 命令 app 的 W 块 VA（pm 经 map_block 映射进 app 根；vfs 客户端
    /// 区块：path @ PATH_OFF、内容 @ DATA_OFF——shell 同款布局；blk
    /// 缓冲 @ offset 0x10000；run 的 argv 转发区 @ SHELL_ARGV_OFF）。
    pub const APP_W_VA: usize = 0x4040_0000;
    /// 单个可执行命令镜像上限（256 KiB，与单次 VFS 数据面传输分块 `FS_CONTENT_MAX = 48,640 B` 彻底解耦，
    /// 受限于 4 KiB W^X 进程装载页上限 `MAX_MAPPED_PAGES * PAGE_SIZE = 512 KiB` 与共享只读镜像区 `system_image::CAPACITY`）。
    pub const IMAGE_CAP: usize = 256 * 1024;
    const _: () = assert!(
        IMAGE_CAP > super::vfs_protocol::FS_CONTENT_MAX
            && IMAGE_CAP <= super::elf::MAX_MAPPED_PAGES * super::elf::PAGE_SIZE
    );

    /// 平铺工具的 4 字节标签，供 PM 标记已启动的进程。
    pub const TAG_ECHO: u32 = 0x6F68_6365; // "echo"
    pub const TAG_LS: u32 = 0x2020_736C; // "ls  "
    pub const TAG_CAT: u32 = 0x2074_6163; // "cat "
    pub const TAG_MKDIR: u32 = 0x6964_6B6D; // "mkdi"
    pub const TAG_RM: u32 = 0x2020_6D72; // "rm  "
    pub const TAG_WRITE: u32 = 0x7469_7277; // "writ"
    pub const TAG_PS: u32 = 0x2020_7370; // "ps  "
    pub const TAG_SNAPSHOT: u32 = 0x7061_6E73; // "snap"
    pub const TAG_ROLLBACK: u32 = 0x6C6C_6F72; // "roll"
    pub const TAG_CAPS: u32 = 0x7370_6163; // "caps"
    pub const TAG_BLKTEST: u32 = 0x746B_6C62; // "blkt"
    pub const TAG_RUN: u32 = 0x206E_7572; // "run "
    /// **Task W1**：ws（workspace 管理命令；第 13 槽——12 槽已满，加新槽）。
    pub const TAG_WS: u32 = 0x2020_7377; // "ws  "
    /// **Task Shell-app（D54）**：shell（第 14 槽；名前 4 字节 "shel"）。
    pub const TAG_SHELL: u32 = 0x6C65_6873; // "shel"
    /// **Task M5（D55）**：wc（第 15 槽；"wc  "）。
    pub const TAG_WC: u32 = 0x2020_6377; // "wc  "
    /// **Task M6**：touch（第 16 槽；"touc"）。
    pub const TAG_TOUCH: u32 = 0x6375_6F74; // "touc"
    /// **Task M6**：pwd（第 17 槽；"pwd "）。
    pub const TAG_PWD: u32 = 0x2064_7770; // "pwd "
    /// **Task M6**：clear（第 18 槽；"clea"）。
    pub const TAG_CLEAR: u32 = 0x6165_6C63; // "clea"
    /// **Task M6**：sleep（第 19 槽；"slee"）。
    pub const TAG_SLEEP: u32 = 0x6565_6C73; // "slee"
    /// **Task M6**：cmp（第 20 槽；"cmp "）。
    pub const TAG_CMP: u32 = 0x2070_6D63; // "cmp "
    /// **Task M6**：blake3sum（第 21 槽；"blak"；≠ TAG_BLKTEST "blkt"）。
    pub const TAG_BLAKE3SUM: u32 = 0x6B61_6C62; // "blak"
    /// **Task M6**：find（第 22 槽；"find"）。
    pub const TAG_FIND: u32 = 0x646E_6966; // "find"
    /// **Task M6**：cp（第 23 槽；"cp  "）。
    pub const TAG_CP: u32 = 0x2020_7063; // "cp  "
    /// **Task M6**：mv（第 24 槽；"mv  "）。
    pub const TAG_MV: u32 = 0x2020_766D; // "mv  "
    /// **Task M8-1**：head（第 25 槽；"head"）。
    pub const TAG_HEAD: u32 = 0x6461_6568; // "head"
    /// **Task M8-1**：tail（第 26 槽；"tail"）。
    pub const TAG_TAIL: u32 = 0x6C69_6174; // "tail"
    /// **Task M8-3**：grep（第 27 槽；"grep"）。
    pub const TAG_GREP: u32 = 0x7065_7267; // "grep"
    /// **Task M8-3**：test（第 28 槽；"test"）。
    pub const TAG_TEST: u32 = 0x7473_6574; // "test"
    /// **Task M7**：lore（第 29 槽；"lore"）。
    pub const TAG_LORE: u32 = 0x6572_6F6C; // "lore"
    /// **Task M7**：netstat（第 30 槽；"nets"）。
    pub const TAG_NETSTAT: u32 = 0x7374_656E; // "nets"
    /// **Task M8-4**：sort（第 31 槽；"sort"）。
    pub const TAG_SORT: u32 = 0x7472_6F73; // "sort"
    /// **Task M8-4**：uniq（第 32 槽；"uniq"）。
    pub const TAG_UNIQ: u32 = 0x7169_6E75; // "uniq"
    /// **Task M8-5**：dd（第 33 槽；"dd  "）。
    pub const TAG_DD: u32 = 0x2020_6464; // "dd  "
    /// **Task M8-6**：tr（第 34 槽；"tr  "）。
    pub const TAG_TR: u32 = 0x2020_7274; // "tr  "
    /// **Task M8-6**：cut（第 35 槽；"cut "）。
    pub const TAG_CUT: u32 = 0x2074_7563; // "cut "
    /// **Phase 2.4b A5**：top（第 36 槽；"top "）。
    pub const TAG_TOP: u32 = 0x2070_6F74; // "top "
    /// **Batch UX-1**：dmesg（第 37 槽；"dmes"）。
    pub const TAG_DMESG: u32 = 0x7365_6D64; // "dmes"
    /// **Batch UX-2**：df（第 38 槽；"df  "）。
    pub const TAG_DF: u32 = 0x2020_6664; // "df  "
    /// **Batch UX-2**：which（第 39 槽；"whic"）。
    pub const TAG_WHICH: u32 = 0x6369_6877; // "whic"
    /// **Batch UX-2**：free（第 40 槽；"free"）。
    pub const TAG_FREE: u32 = 0x6565_7266; // "free"
    /// **Batch UX-2**：uptime（第 41 槽；"upti"）。
    pub const TAG_UPTIME: u32 = 0x6974_7075; // "upti"
    /// **Batch UX-2**：uname（第 42 槽；"unam"）。
    pub const TAG_UNAME: u32 = 0x6D61_6E75; // "unam"
    /// **Batch UX-3**：more（第 43 槽；"more"）。
    pub const TAG_MORE: u32 = 0x6572_6F6D; // "more"
    /// **Batch UX-3**：edit（第 44 槽；"edit"）。
    pub const TAG_EDIT: u32 = 0x7469_6465; // "edit"
    /// **Foundation 3**：kill（第 45 槽；"kill"）。
    pub const TAG_KILL: u32 = 0x6C6C_696B; // "kill"
    /// **ADR-T1**：env（第 46 槽；"env "）。
    pub const TAG_ENV: u32 = 0x2076_6E65; // "env "
    /// **Net Tools**：ifconfig（第 47 槽；"ifco"）。
    pub const TAG_IFCONFIG: u32 = 0x6F63_6669; // "ifco"
    /// **Net Tools**：ping（第 48 槽；"ping"）。
    pub const TAG_PING: u32 = 0x676E_6970; // "ping"
    /// **Net Tools**：dns（第 49 槽；"dns "）。
    pub const TAG_DNS: u32 = 0x2073_6E64; // "dns "
    /// **Net Tools**：curl（第 50 槽；"curl"）。
    pub const TAG_CURL: u32 = 0x6C72_7563; // "curl"
    /// **ADR-T6**：shutdown（第 51 槽；"shut"）。
    pub const TAG_SHUTDOWN: u32 = 0x7475_6873; // "shut"
    /// **ADR-T9**：lsdev（第 52 槽；"lsde"）。
    pub const TAG_LSDEV: u32 = 0x6564_736C; // "lsde"
    /// **ADR-T10**：du（第 53 槽；"du  "）。
    pub const TAG_DU: u32 = 0x2020_7564; // "du  "
    /// **ADR-T10**：lz4（第 54 槽；"lz4 "）。
    pub const TAG_LZ4: u32 = 0x2034_7A6C; // "lz4 "
    /// **ADR-T10**：stress（第 55 槽；"stre"）。
    pub const TAG_STRESS: u32 = 0x6572_7473; // "stre"
    /// **UX**：fastfetch（第 56 槽；"fast"）。
    pub const TAG_FASTFETCH: u32 = 0x7473_6166; // "fast"

    /// 名前 4 字节 tag（不足右侧空格补齐；与 TAG_* / run.sh 派生同规则）。
    pub fn tag_from_name(name: &str) -> u32 {
        let b = name.as_bytes();
        let mut t = [b' '; 4];
        let n = b.len().min(4);
        t[..n].copy_from_slice(&b[..n]);
        u32::from_le_bytes(t)
    }

    /// /bin 命令表条目（tag ↔ 显示名）。
    pub struct BinApp {
        pub tag: u32,
        pub name: &'static str,
    }

    /// 精确匹配只读发行镜像中的系统工具路径。
    pub fn sealed_bin_app(path: &[u8]) -> Option<&'static BinApp> {
        let name = path.strip_prefix(b"/bin/")?;
        BIN_APPS.iter().find(|app| app.name.as_bytes() == name)
    }

    /// 系统命令镜像的目录顺序。
    pub const BIN_APPS: &[BinApp] = &[
        BinApp {
            tag: TAG_ECHO,
            name: "echo",
        },
        BinApp {
            tag: TAG_LS,
            name: "ls",
        },
        BinApp {
            tag: TAG_CAT,
            name: "cat",
        },
        BinApp {
            tag: TAG_MKDIR,
            name: "mkdir",
        },
        BinApp {
            tag: TAG_RM,
            name: "rm",
        },
        BinApp {
            tag: TAG_WRITE,
            name: "write",
        },
        BinApp {
            tag: TAG_PS,
            name: "ps",
        },
        BinApp {
            tag: TAG_SNAPSHOT,
            name: "snapshot",
        },
        BinApp {
            tag: TAG_ROLLBACK,
            name: "rollback",
        },
        BinApp {
            tag: TAG_CAPS,
            name: "caps",
        },
        BinApp {
            tag: TAG_BLKTEST,
            name: "blktest",
        },
        BinApp {
            tag: TAG_RUN,
            name: "run",
        },
        BinApp {
            tag: TAG_WS,
            name: "ws",
        },
        BinApp {
            tag: TAG_SHELL,
            name: "shell",
        },
        BinApp {
            tag: TAG_WC,
            name: "wc",
        },
        BinApp {
            tag: TAG_TOUCH,
            name: "touch",
        },
        BinApp {
            tag: TAG_PWD,
            name: "pwd",
        },
        BinApp {
            tag: TAG_CLEAR,
            name: "clear",
        },
        BinApp {
            tag: TAG_SLEEP,
            name: "sleep",
        },
        BinApp {
            tag: TAG_CMP,
            name: "cmp",
        },
        BinApp {
            tag: TAG_BLAKE3SUM,
            name: "blake3sum",
        },
        BinApp {
            tag: TAG_FIND,
            name: "find",
        },
        BinApp {
            tag: TAG_CP,
            name: "cp",
        },
        BinApp {
            tag: TAG_MV,
            name: "mv",
        },
        BinApp {
            tag: TAG_HEAD,
            name: "head",
        },
        BinApp {
            tag: TAG_TAIL,
            name: "tail",
        },
        BinApp {
            tag: TAG_GREP,
            name: "grep",
        },
        BinApp {
            tag: TAG_TEST,
            name: "test",
        },
        BinApp {
            tag: TAG_LORE,
            name: "lore",
        },
        BinApp {
            tag: TAG_NETSTAT,
            name: "netstat",
        },
        BinApp {
            tag: TAG_SORT,
            name: "sort",
        },
        BinApp {
            tag: TAG_UNIQ,
            name: "uniq",
        },
        BinApp {
            tag: TAG_DD,
            name: "dd",
        },
        BinApp {
            tag: TAG_TR,
            name: "tr",
        },
        BinApp {
            tag: TAG_CUT,
            name: "cut",
        },
        BinApp {
            tag: TAG_TOP,
            name: "top",
        },
        BinApp {
            tag: TAG_DMESG,
            name: "dmesg",
        },
        BinApp {
            tag: TAG_DF,
            name: "df",
        },
        BinApp {
            tag: TAG_WHICH,
            name: "which",
        },
        BinApp {
            tag: TAG_FREE,
            name: "free",
        },
        BinApp {
            tag: TAG_UPTIME,
            name: "uptime",
        },
        BinApp {
            tag: TAG_UNAME,
            name: "uname",
        },
        BinApp {
            tag: TAG_MORE,
            name: "more",
        },
        BinApp {
            tag: TAG_EDIT,
            name: "edit",
        },
        BinApp {
            tag: TAG_KILL,
            name: "kill",
        },
        BinApp {
            tag: TAG_ENV,
            name: "env",
        },
        BinApp {
            tag: TAG_IFCONFIG,
            name: "ifconfig",
        },
        BinApp {
            tag: TAG_PING,
            name: "ping",
        },
        BinApp {
            tag: TAG_DNS,
            name: "dns",
        },
        BinApp {
            tag: TAG_CURL,
            name: "curl",
        },
        BinApp {
            tag: TAG_SHUTDOWN,
            name: "shutdown",
        },
        BinApp {
            tag: TAG_LSDEV,
            name: "lsdev",
        },
        BinApp {
            tag: TAG_DU,
            name: "du",
        },
        BinApp {
            tag: TAG_LZ4,
            name: "lz4",
        },
        BinApp {
            tag: TAG_STRESS,
            name: "stress",
        },
        BinApp {
            tag: TAG_FASTFETCH,
            name: "fastfetch",
        },
    ];
}

/// service-blk 块设备服务协议（Task J4，D50；service_blk.rs / service_pm /
/// service_shell / run.sh 互指）。
///
/// RAM disk 块设备层（FS 无关地基，不预设 FS 格式）：专用区域
/// 0x8A000000..0x8C000000（32MiB，hivebase 分配器预留 + A guest G 阶段
/// 恒等 RW + 内核 VS 根 U=1 RW——服务 VU 直读直写数据面）。块 = 512B，
/// 32MiB = 65536 块，**块号寻址**（无目录/文件/inode 语义——FS 待用户设计）。
///
/// 数据面（禁止 IPC 消息流冒充）：客户端（shell）经 MM alloc 的共享区块
/// 承载 512B 缓冲（块内 offset 由请求携带）；服务经 MM map 命令把该区块
/// HPA 映射进自身根（SCRATCH_VA）后逐字节搬运——read = RAM disk VA →
/// 共享块、write = 共享块 → RAM disk VA。越界块号 → 结构化错误。
///
/// 服务形态（与 exec/shell 同模式，D46/D49）：映像 QEMU loader 装入共享
/// cache 区 0x89A00000（R|X），pm 经 process_create 运行期创建（slot 11）；
/// 可写状态块经 MM alloc/map_block(0x40400000, RW)（J4 裁决：用 J 相位
/// 释放的 G botX 块）；boot 时注册 IPC-REG 进程 provider「blk 」（D42
/// 统一键空间）；退出走 pm 协议（批准时撤销 watch → 无死亡记录）。
pub mod blk_protocol {
    /// service-blk 常驻块设备服务固定 PID。
    pub const BLK_PID: usize = 5;
    /// blk 映像在共享只读包缓存区的 GPA/VA（`0x8900_0000 + 0xA0_0000`）。
    pub const BLK_CACHE_HPA: usize = 0x89A0_0000;
    /// 命令 1：read（块号, 目标共享块 HPA, 块内 offset）——RAM disk →
    /// 共享块。请求 [4..12]=块号 u64 LE、[12..20]=HPA u64 LE、
    /// [20..24]=offset u32 LE、[24..28]=disk_id u32 LE（0=RAM disk，
    /// 1=virtio-blk FAT，2=virtio-blk lore；旧客户端清零 = 盘 0）。
    /// 回复 [0]=1、[4..8]=err、[8..16]=搬运字节数。
    pub const CMD_READ: u8 = 1;
    /// 命令 2：write（块号, 源共享块 HPA, 块内 offset）——共享块 →
    /// RAM disk。请求/回复布局同 read。FS-FAT-W：盘 1 走 virtio OUT。
    pub const CMD_WRITE: u8 = 2;
    /// 命令 3：size。请求 [4..8]=disk_id u32 LE（旧客户端清零 = 盘 0）。
    /// 回复 [0]=3、[4..8]=err、[8..16]=块总数 u64、[16..24]=块字节数 u64。
    /// 盘 1 的块总数 = virtio-blk config capacity，不猜 64MiB。
    pub const CMD_SIZE: u8 = 3;
    /// RAM disk（disk_id 缺省 / 旧客户端）。
    pub const DISK_RAM: u32 = 0;
    /// virtio-blk 第二盘（FAT `/mnt/disk`）。
    pub const DISK_VIRTIO: u32 = 1;
    /// Workspace CAS，只有 service-store 可请求；单扇区数据经 PM 预映射页交换。
    pub const DISK_STORE: u32 = 2;
    pub const STORE_SECTOR_OFF: usize = 0x8000;
    /// CMD_READ/WRITE 的 disk_id 偏移。
    pub const DISK_ID_OFF_RW: usize = 24;
    /// CMD_SIZE 的 disk_id 偏移。
    pub const DISK_ID_OFF_SIZE: usize = 4;
    /// 命令 4：shutdown（pm → blk）——blk 走 pm 退出协议
    /// （exit_request → 批准 → 内核 exit；批准等待期间继续服务 1-3）。
    pub const CMD_SHUTDOWN: u8 = 4;
    /// RAM disk GPA 窗口基址（32MiB，由 PM 经 `KCAP_DEV_MAP` 仅映射进 `BLK_PID` 私有地址空间）。
    pub const RAMDISK_GPA_BASE: usize = 0x8A00_0000;
    /// RAM disk 在 `service-blk` 私有地址空间内的数据面 VA（0x4200_0000..0x4400_0000）。
    pub const RAMDISK_VBASE: usize = 0x4200_0000;
    /// `service-blk` 私有 VirtIO-blk MMIO 映射基址（2×4KiB 页：`+0x0000`=FAT，`+0x1000`=Lore）。
    pub const BLK_MMIO_VA: usize = 0x40C0_0000;
    /// RAM disk 大小（32MiB）。
    pub const RAMDISK_VSIZE: usize = 0x0200_0000;
    /// 块大小（512B，D50）。
    pub const BLOCK_SIZE: usize = 512;
    /// 块总数（32MiB / 512B = 65536）。
    pub const BLOCK_COUNT: usize = RAMDISK_VSIZE / BLOCK_SIZE;
    /// 服务自注册的进程 provider 名（"blk " 的 u32 LE；D42 统一键空间）。
    pub const NAME_BLK: u32 = 0x206B_6C62;
    /// blk 可写状态块 VA（MM alloc 的 2MiB 区块，pm 经 map_block 映射进
    /// blk 根）：栈 0x40400000..0x40404000（16KiB，向下生长）、recv/send
    /// 消息缓冲 0x40404100 起（各 40B）。
    pub const BLK_W_VA: usize = 0x4040_0000;
    /// blk 栈顶（blk_entry.S 设置；栈向下生长 16KiB）。
    pub const BLK_STACK_TOP: usize = BLK_W_VA + 0x4000;
    /// pm 侧分配 blk 可写块的瞬时映射 VA（pm 根内空闲段；仅 pm 记账用）。
    pub const BLK_W_VA_PM: usize = 0x50A0_0000;
    /// blk 侧共享客户端区块的瞬时映射 VA（MM map 数据面；与可写块 VA
    /// 不重叠——可写块在用户区 0x40400000，本 VA 在 0x50C00000 段；避开
    /// store/pm 的 0x50600000 段瞬时 VA 复用）。
    pub const SCRATCH_VA: usize = 0x50C0_0000;
    /// pm → blk 的 go 魔数（payload[0..4]；创建 + 可写块映射后发送）。
    /// FS-BLK：`[4..12]=W_GPA` u64 LE（QueuePFN 用；旧 GO 未写 = 0 →
    /// 跳过 virtio init，盘 1 → [`ERR_INVALID_ARG`]）。
    pub const GO_MAGIC: u32 = 0x4B00_0001;
    /// 服务错误码（0=Success；结构化，禁止空结果吞没）。
    pub const ERR_SUCCESS: u32 = 0;
    /// 块号越界（盘 0：≥ 65536；盘 1：≥ virtio capacity）。
    pub const ERR_OUT_OF_RANGE: u32 = 1;
    /// 参数非法（共享块映射失败 / offset + 512 > 2MiB / 未知 disk_id /
    /// 盘 1 未初始化）。
    pub const ERR_INVALID_ARG: u32 = 2;
    /// 曾用于盘 1 只读锁（FS-BLK/FS-FAT）。FS-FAT-W 后盘 1 可写；码保留。
    pub const ERR_READ_ONLY: u32 = 3;
    /// 权限拒绝（非授权发送方请求受限磁盘或关机）。
    pub const ERR_CAP_DENIED: u32 = 4;

    /// 从请求载荷取 disk_id（零兼容：全零载荷 → 盘 0）。
    /// host 单测用；guest 路径必须走 volatile `payload_u32`。
    pub fn disk_id(cmd: u8, payload: &[u8; 32]) -> u32 {
        let off = if cmd == CMD_SIZE {
            DISK_ID_OFF_SIZE
        } else {
            DISK_ID_OFF_RW
        };
        u32::from_le_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ])
    }
}

#[cfg(test)]
mod blk_disk_id_tests {
    use super::blk_protocol::{
        disk_id, CMD_READ, CMD_SIZE, CMD_WRITE, DISK_ID_OFF_RW, DISK_ID_OFF_SIZE, DISK_RAM,
        DISK_VIRTIO,
    };

    #[test]
    fn disk_id_zero_compat() {
        let p = [0u8; 32];
        assert_eq!(disk_id(CMD_READ, &p), DISK_RAM);
        assert_eq!(disk_id(CMD_WRITE, &p), DISK_RAM);
        assert_eq!(disk_id(CMD_SIZE, &p), DISK_RAM);
    }

    #[test]
    fn disk_id_rw_at_24_size_at_4() {
        let mut p = [0u8; 32];
        p[DISK_ID_OFF_RW..DISK_ID_OFF_RW + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
        assert_eq!(disk_id(CMD_READ, &p), DISK_VIRTIO);
        assert_eq!(disk_id(CMD_WRITE, &p), DISK_VIRTIO);
        assert_eq!(disk_id(CMD_SIZE, &p), DISK_RAM);
        p[DISK_ID_OFF_SIZE..DISK_ID_OFF_SIZE + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
        assert_eq!(disk_id(CMD_SIZE, &p), DISK_VIRTIO);
    }
}

/// service-net 网络渠道服务协议（Task H，D16/D26/R7；service_net.rs /
/// service_pm / net_test.rs / net crate / run.sh 互指）。
///
/// 渠道协议（R7 裁决 2026-08-15 后的数据面形态）：
/// - 命令：CMD_SEND(1)/CMD_RECV(2)/CMD_METRICS(3)/CMD_SWITCH(4)/CMD_SHUTDOWN(5)。
/// - GO（pm → net）：payload[0..4]=GO_MAGIC、[4..8]=初始渠道 id u32
///   （CHANNEL_VIRTIO=1 / CHANNEL_SIMULATED=2）、[8..16]=DMA 块 HPA u64 LE。
/// - **帧数据面（R7）**：客户端块 HPA 在 net 创建后由 pm 经内核 map_block
///   **预映射**进 net 根（NET_SCRATCH_VA——R7 裁决：MM 在 H 时刻已死，
///   服务不再走 MM CMD_MAP/SCRATCH 流程；请求里的 HPA 参数保留但服务侧
///   以预映射 VA 为准）。CMD_SEND 请求 [4..12]=客户端块 HPA u64 LE、
///   [12..16]=块内 offset u32 LE、[16..20]=帧长 u32 LE——服务从
///   NET_SCRATCH_VA + offset 拷贝帧字节（IPC payload 只带元数据，禁止
///   消息流冒充帧数据面）。CMD_RECV 请求同布局（[16..20]=缓冲上限 u32）——
///   服务收到帧后写回 NET_SCRATCH_VA + offset，回复 [8..16]=帧长 u64 LE。
/// - CMD_SWITCH 请求 [4..8]=目标渠道 id——**热切换驱动**（app 零修改：
///   渠道选择在服务侧，GO 语义两轮相同，D26）。
/// - CMD_METRICS：无参数；回复 [4..8]=err、[8..16]=throughput_bps u64、
///   [16..24]=rx_bytes u64、[24..28]=rx_frames u32；完整指标行
///   由服务日志打印（run.sh 判定）。
/// - CMD_SHUTDOWN（pm → net）：走 pm 退出协议（批准等待期间继续服务 1-4，
///   blk 同款 D43 teardown 可读）。
/// - 服务错误码：ERR_NOT_READY=1（帧未到，重试）、ERR_INVALID_ARG=2、
///   ERR_BAD_CHANNEL=3、ERR_DEVICE=4、ERR_BUF_TOO_SMALL=5。
///
/// 服务形态（与 exec/shell/blk 同模式，D46/D49/D50）：映像 QEMU loader 装入
/// 共享 cache 区 0x89C00000（R|X）；可写状态块 + DMA 块（virtio 环/缓冲 +
/// simulated 回环缓冲）经 pm alloc + map_block（R7 阶段 1 六分配，区块池
/// 数学见 service_pm h_scenario 头注释）；boot 注册 IPC-REG 进程 provider
/// 「net 」；退出走 pm 协议（批准时撤销 watch → 无死亡记录）。
pub mod net_protocol {
    /// service-net 常驻受监督网络渠道服务的固定 PID。
    pub const NET_PID: usize = 8;
    /// net 映像在共享只读包缓存区的 GPA/VA（`0x8900_0000 + 0xC0_0000`）。
    pub const NET_CACHE_HPA: usize = 0x89C0_0000;
    /// 命令 1：send（帧从客户端块 → 渠道 TX）。
    pub const CMD_SEND: u8 = 1;
    /// 命令 2：recv（渠道 RX → 客户端块）。
    pub const CMD_RECV: u8 = 2;
    /// 命令 3：metrics（当前渠道累计指标）。
    pub const CMD_METRICS: u8 = 3;
    /// 命令 4：switch（热切换驱动）。
    pub const CMD_SWITCH: u8 = 4;
    /// 命令 5：shutdown（pm → net：走 pm 退出协议）。
    pub const CMD_SHUTDOWN: u8 = 5;
    /// 命令 6：ifconfig（查询/配置网卡状态、IPv4/掩码/网关/DNS 及 ARP/DNS 缓存）。
    pub const CMD_IFCONFIG: u8 = 6;
    /// 命令 7：ping（发送单次 ICMPv4 Echo Request 并阻塞等待 Echo Reply 或超时）。
    pub const CMD_PING: u8 = 7;
    /// 命令 8：dns（解析主机名 IPv4 地址：字面量 / 静态表 / 缓存 / UDP:53 RFC 1035 A 查询）。
    pub const CMD_DNS: u8 = 8;
    /// 命令 9：http（发起单流 TCP + HTTP/1.x GET/HEAD 请求，响应头与正文写入调用方共享工作块）。
    pub const CMD_HTTP: u8 = 9;

    /// `CMD_IFCONFIG` 子操作码（编码于 `payload[1]`）。
    pub const IFCFG_OP_GET: u8 = 0;
    pub const IFCFG_OP_SET_LINK: u8 = 1;
    pub const IFCFG_OP_SET_IPV4: u8 = 2;
    pub const IFCFG_OP_SET_GW: u8 = 3;
    pub const IFCFG_OP_SET_DNS: u8 = 4;
    pub const IFCFG_OP_FLUSH_ARP: u8 = 5;
    pub const IFCFG_OP_FLUSH_DNS: u8 = 6;

    /// `CMD_DNS` 子操作码与解析来源标签。
    pub const DNS_OP_RESOLVE: u8 = 0;
    pub const DNS_SRC_LITERAL: u8 = 0;
    pub const DNS_SRC_CACHE: u8 = 1;
    pub const DNS_SRC_WIRE: u8 = 2;

    /// `CMD_HTTP` 请求方法（编码于 `payload[1]`）。
    pub const HTTP_METHOD_GET: u8 = 0;
    pub const HTTP_METHOD_HEAD: u8 = 1;
    /// 渠道 id：virtio（真实设备 + 宿主 echo helper 往返）。
    pub const CHANNEL_VIRTIO: u32 = 1;
    /// 渠道 id：simulated（内部回环 + token bucket 限速）。
    pub const CHANNEL_SIMULATED: u32 = 2;
    /// pm → net 的 go 魔数（payload[0..4]；创建 + 三块映射后发送）。
    pub const GO_MAGIC: u32 = 0x4C00_0001;
    /// pm → app 的 go 魔数（payload[0..4]；两轮相同——GO 语义两轮相同，D26）。
    pub const APP_GO_MAGIC: u32 = 0x4C00_0002;
    /// app → pm 的轮次结果魔数。完整 32-byte payload 布局由下方 codec 持有。
    pub const APP_RESULT_MAGIC: u32 = 0x4C00_0003;
    /// app 结果：magic[0..4]、round_ok[4..8]、throughput_bps[8..16]、
    /// rx_frames[16..20]、echo_samples[20..24]、avg_ticks[24..32]。
    /// 固定帧长下 rx_bytes = rx_frames × FRAME_LEN，不占第二个 wire 字段。
    pub fn encode_app_result(
        payload: &mut [u8; 32],
        round_ok: u32,
        throughput_bps: u64,
        rx_frames: u32,
        echo_samples: u32,
        avg_ticks: u64,
    ) {
        payload[0..4].copy_from_slice(&APP_RESULT_MAGIC.to_le_bytes());
        payload[4..8].copy_from_slice(&round_ok.to_le_bytes());
        payload[8..16].copy_from_slice(&throughput_bps.to_le_bytes());
        payload[16..20].copy_from_slice(&rx_frames.to_le_bytes());
        payload[20..24].copy_from_slice(&echo_samples.to_le_bytes());
        payload[24..32].copy_from_slice(&avg_ticks.to_le_bytes());
    }

    /// 从 ecall 后的消息缓冲读取结果；逐字节 volatile 保留 PM 对跨 ecall
    /// 缓冲的真实加载纪律，且不依赖 payload 的 u32/u64 对齐。
    pub fn decode_app_result(payload: &[u8; 32]) -> Option<(u32, u64, u64, u32, u64)> {
        fn word(payload: &[u8; 32], offset: usize) -> u32 {
            let mut bytes = [0; 4];
            for (i, byte) in bytes.iter_mut().enumerate() {
                // SAFETY: callers below use only offsets whose four bytes fit in payload.
                *byte = unsafe { core::ptr::read_volatile(payload.as_ptr().add(offset + i)) };
            }
            u32::from_le_bytes(bytes)
        }
        fn double_word(payload: &[u8; 32], offset: usize) -> u64 {
            u64::from(word(payload, offset)) | (u64::from(word(payload, offset + 4)) << 32)
        }
        if word(payload, 0) != APP_RESULT_MAGIC {
            return None;
        }
        let frames = word(payload, 16);
        Some((
            word(payload, 4),
            u64::from(frames) * FRAME_LEN as u64,
            double_word(payload, 8),
            word(payload, 20),
            double_word(payload, 24),
        ))
    }
    /// 服务自注册的进程 provider 名（"net " 的 u32 LE；D42 统一键空间）。
    pub const NAME_NET: u32 = 0x2074_656E;
    /// net 可写状态块 VA（MM alloc 区块，pm 经 map_block 映射进 net 根）：
    /// 栈 0x40400000..0x40404000（16KiB，向下生长）、recv/reply 消息缓冲、
    /// 驱动状态区 0x40420000 起（virtio/simulated driver 实例 + 帧临时缓冲）。
    pub const NET_W_VA: usize = 0x4040_0000;
    /// net 栈顶（net_entry.S 设置；栈向下生长 16KiB）。
    pub const NET_STACK_TOP: usize = NET_W_VA + 0x4000;
    /// net DMA 块 VA（MM alloc 区块，pm 经 map_block 映射进 net 根）：
    /// virtio 描述符/avail/used 环 + RX/TX 帧缓冲池（布局见 net crate
    /// virtio::DESC_TX_OFF 等——设备 DMA 区，寄存器写 HPA）。
    pub const NET_DMA_VA: usize = 0x40A0_0000;
    /// net 根内对客户端块（app 块）的**预映射 VA**（R7：pm 在 net 创建后
    /// GO 前经内核 map_block 预映射，服务 CMD_SEND/RECV 直接经本 VA 搬运——
    /// MM 在 H 时刻已死，不再走 MM CMD_MAP/SCRATCH 流程）。
    pub const NET_SCRATCH_VA: usize = 0x40C0_0000;
    /// `service-net` 私有 VirtIO-net MMIO 映射 VA（1×4KiB 页，由 PM 经 `KCAP_DEV_MAP` 仅映射进 `service-net`）。
    pub const NET_MMIO_VA: usize = 0x40E0_0000;
    /// `service-net` 按需经 `MM` `CMD_MAP` 瞬时映射任意调用方共享工作块的 VA（2MiB 对齐）。
    pub const NET_CLIENT_SCRATCH_VA: usize = 0x50E0_0000;
    /// net-test app 可写块 VA（MM alloc 区块，pm 经 map_block 映射进 app 根）：
    /// 栈 0x40400000..0x40404000、recv/reply 缓冲、帧缓冲 0x40408000
    /// （发送区）/ 0x4040A000（接收区）。
    pub const APP_W_VA: usize = 0x4040_0000;
    /// app 栈顶（app entry 设置；栈向下生长 16KiB）。
    pub const APP_STACK_TOP: usize = APP_W_VA + 0x4000;
    /// app 块内帧发送区偏移（8 × 1024B = 8KiB）。
    pub const APP_TX_OFF: usize = 0x8000;
    /// app 块内帧接收区偏移（8 × 1024B）。
    pub const APP_RX_OFF: usize = 0xA000;
    /// 每轮帧数（8 帧——simulated 队列容量 = SIM_QUEUE_CAP 8）。
    pub const FRAMES_PER_ROUND: usize = 8;
    /// 帧总长（14B 以太头 + 1010B payload；与 net_echo.py 定长帧互指）。
    pub const FRAME_LEN: usize = 1024;
    /// EtherType（POC 私有 L2 协议标签，Deferred ③：真实 IP 栈另立）。
    pub const ETHERTYPE_POC: u16 = 0x88B5;
    /// EtherType（跨 QEMU L2/UDP Lore 增量 CAS 同步帧协议标签）。
    pub const ETHERTYPE_LORE_SYNC: u16 = 0x88B6;
    /// 服务错误码（0=Success；结构化）。
    pub const ERR_SUCCESS: u32 = 0;
    /// 帧未就绪（recv 无帧/限速未到——调用方重试）。
    pub const ERR_NOT_READY: u32 = 1;
    /// 参数非法（offset/长度越界等）。
    pub const ERR_INVALID_ARG: u32 = 2;
    /// 未知渠道 id。
    pub const ERR_BAD_CHANNEL: u32 = 3;
    /// 设备错误（virtio 初始化/发送确认失败）。
    pub const ERR_DEVICE: u32 = 4;
    /// 缓冲不足（帧大于缓冲上限）。
    pub const ERR_BUF_TOO_SMALL: u32 = 5;
    /// 权限拒绝（缺少 `CAP_IPC_USE` 或受限包尝试篡改网卡全局配置）。
    pub const ERR_CAP_DENIED: u32 = 6;
    /// 网卡处于管理关闭态（`eth0 down`）。
    pub const ERR_NET_DOWN: u32 = 7;
    /// ARP/ICMP/DNS/TCP 等待超时。
    pub const ERR_TIMEOUT: u32 = 8;
    /// 目标网络不可达（无网关或 ARP 解析失败）。
    pub const ERR_UNREACHABLE: u32 = 9;
    /// DNS 域名不存在或无 A 记录（`NXDOMAIN` / 空应答）。
    pub const ERR_DNS_NXDOMAIN: u32 = 10;
    /// TCP 对端拒绝连接（收到 `RST`）。
    pub const ERR_CONN_REFUSED: u32 = 11;
    /// 远端协议响应格式非法（DNS/HTTP 报文畸形）。
    pub const ERR_PROTOCOL: u32 = 12;

    /// ARP 缓存快照上限（与 `crates/net` 保持一致）。
    pub const ARP_SNAPSHOT_CAP: usize = 8;
    /// DNS 缓存快照上限（与 `crates/net` 保持一致）。
    pub const DNS_SNAPSHOT_CAP: usize = 8;
    pub const DNS_NAME_SNAPSHOT_MAX: usize = 48;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(C)]
    pub struct ArpSnapshotEntry {
        pub ip: [u8; 4],
        pub mac: [u8; 6],
        pub valid: u8,
        pub _pad: u8,
    }

    impl ArpSnapshotEntry {
        pub const EMPTY: Self = Self {
            ip: [0; 4],
            mac: [0; 6],
            valid: 0,
            _pad: 0,
        };
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(C)]
    pub struct DnsSnapshotEntry {
        pub ip: [u8; 4],
        pub ttl_secs: u32,
        pub name_len: u8,
        pub valid: u8,
        pub _pad: [u8; 2],
        pub name: [u8; DNS_NAME_SNAPSHOT_MAX],
    }

    impl DnsSnapshotEntry {
        pub const EMPTY: Self = Self {
            ip: [0; 4],
            ttl_secs: 0,
            name_len: 0,
            valid: 0,
            _pad: [0; 2],
            name: [0; DNS_NAME_SNAPSHOT_MAX],
        };
    }

    /// `CMD_IFCONFIG` (`IFCFG_OP_GET`) 写入调用方共享工作块的完整网卡与微协议栈快照。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(C)]
    pub struct NetIfSnapshot {
        pub active_channel: u32,
        pub link_up: u8,
        pub prefix_len: u8,
        pub mac: [u8; 6],
        pub ipv4: [u8; 4],
        pub gateway: [u8; 4],
        pub dns_server: [u8; 4],
        pub mtu: u16,
        pub arp_count: u8,
        pub dns_count: u8,
        pub rx_frames: u64,
        pub rx_bytes: u64,
        pub tx_frames: u64,
        pub tx_bytes: u64,
        pub throughput_bps: u64,
        pub drops: u32,
        pub arp_hits: u32,
        pub arp_misses: u32,
        pub icmp_rx: u32,
        pub icmp_tx: u32,
        pub dns_queries: u32,
        pub tcp_conns: u32,
        pub _reserved: u32,
        pub arp_entries: [ArpSnapshotEntry; ARP_SNAPSHOT_CAP],
        pub dns_entries: [DnsSnapshotEntry; DNS_SNAPSHOT_CAP],
    }

    impl NetIfSnapshot {
        pub const EMPTY: Self = Self {
            active_channel: CHANNEL_VIRTIO,
            link_up: 1,
            prefix_len: 24,
            mac: [0; 6],
            ipv4: [0; 4],
            gateway: [0; 4],
            dns_server: [0; 4],
            mtu: 1500,
            arp_count: 0,
            dns_count: 0,
            rx_frames: 0,
            rx_bytes: 0,
            tx_frames: 0,
            tx_bytes: 0,
            throughput_bps: 0,
            drops: 0,
            arp_hits: 0,
            arp_misses: 0,
            icmp_rx: 0,
            icmp_tx: 0,
            dns_queries: 0,
            tcp_conns: 0,
            _reserved: 0,
            arp_entries: [ArpSnapshotEntry::EMPTY; ARP_SNAPSHOT_CAP],
            dns_entries: [DnsSnapshotEntry::EMPTY; DNS_SNAPSHOT_CAP],
        };
    }

    #[cfg(test)]
    mod result_tests {
        use super::*;

        #[test]
        fn result_roundtrip_uses_exact_message_payload_and_preserves_u64_metrics() {
            let mut msg = shared::Message::new();
            assert_eq!(core::mem::size_of::<shared::Message>(), 40);
            assert_eq!(msg.payload.len(), 32);
            let throughput = u64::MAX - 7;
            let average = 0xF123_4567_89AB_CDEF;
            encode_app_result(&mut msg.payload, 0, throughput, 8, 8, average);
            assert_eq!(&msg.payload[24..32], &average.to_le_bytes());
            assert_eq!(
                decode_app_result(&msg.payload),
                Some((0, 8 * FRAME_LEN as u64, throughput, 8, average))
            );
        }

        #[test]
        fn result_failure_empty_samples_and_real_zero_average_stay_distinct() {
            let mut payload = [0; 32];
            encode_app_result(&mut payload, 3, 17, 0, 0, 0);
            assert_eq!(decode_app_result(&payload), Some((3, 0, 17, 0, 0)));
            encode_app_result(&mut payload, 0, 23, 1, 1, 0);
            assert_eq!(
                decode_app_result(&payload),
                Some((0, FRAME_LEN as u64, 23, 1, 0))
            );
            payload[0] ^= 1;
            assert_eq!(decode_app_result(&payload), None);
        }
    }
}

/// service-vfs 虚拟文件系统服务协议（Task FS-1，D51/D52；service_vfs.rs /
/// service_pm / service_shell / run.sh 互指）。
///
/// 架构（D51 方案 C + FS-VFS）：路径经 `crates/fs` `match_mount` +
/// `walk`（Linux VFS：path_init → link_path_walk 的用户态对应；契约 =
/// 虚拟 Inode，无 dentry/file）。`/` = lorefs、`/tmp` = tmpfs、`/mnt/disk`
/// FAT 后置（FS-FAT，经 `/mnt` 暴露）。快照/回滚 = lore 分支，不进 Inode。
/// 接口面 = IPC 协议 + 共享块数据面（零新 syscall）；vfs ↔ store 经 IPC
/// （后端单一所有者 = store 不变——lorefs 对象只经 store 既有命令
/// commit/checkout/branch/branch-tip/history 存取）。
///
/// 服务形态：**镜像无静态槽**（cache 区 8 槽与内核 guest 区 16 块均已满，
/// 行级核实 2026-08-16）——flat 镜像由 run.sh 装入 RAM disk 未用区
/// 0x8A200000（blktest 仅用块 42，无冲突），pm 运行期复制进 MM 池块
/// （内核 guest 区 HPA → process_create RWX 映射 → .bss 可写）后创建，
/// = D46「运行期从存储装载程序」+ D50 RAM disk 数据面的组合延伸。
/// vfs 合计恰好 1 个 MM 块（镜像块兼作全部可写状态：64KiB 链接栈 +
/// 1MiB bump 堆 + tmpfs——不占独立可写块）。
///
/// 数据面（请求 payload 布局，全部 32B 内）：
/// `[0]=cmd`、`[4..12]=客户端区块 HPA u64 LE`、`[12..16]=path 块内
/// offset u32 LE`、`[16..20]=path 长 u32 LE`、`[20..24]=data 块内
/// offset u32 LE`、`[24..28]=data 长 u32 LE`、`[28..32]=READ/WRITE
/// offset u32 LE`（FS-2 读 / FS-3 写；LS/STAT 不读）。路径与内容字节在客户端
/// 区块（vfs 经 MM map 映射进自身根的 [`SCRATCH_VA`] 后读写，与
/// store/blk 同款共享块数据面；禁止 IPC 消息流冒充内容）。
///
/// 客户端区块内布局约定（vfs_protocol 定义、客户端遵守）：
/// - `[0x0..STORE_IO_SIZE)`：vfs ↔ store 数据面（E4 ①b 起 48KiB；store
///   协议内容硬编码 offset 0）。AD-3 `/bin/shell` 镜像块即客户端块，
///   `.text` 落在本区——vfs `StoreIpc` 对每次 store 往返 save/restore
///   本区（见 service_vfs），否则 FS-4 STAT checkout 会盖掉 execute_line。
/// - `[PATH_OFF..)`：路径字节；`[DATA_OFF..)`：内容/ls 结果字节。
///
/// 回复：`[0]=命令回显、[4..8]=err、[8..16]=值 0、[16..24]=值 1`
/// （READ：值 0 = **本次返回字节数**；STAT：kind / 字节数（FS-4，目录 0）；
/// LS：结果字节数；SNAPSHOT：分支 tip seq/0）。
///
/// 错误码（结构化，禁止空结果吞没）：0=Success、1=ENOENT、2=EISDIR、
/// 3=ENOTDIR、4=EEXIST、5=ENOSPC、6=EINVAL 路径、7=CapDenied
/// （pm cap_query 无 FS_READ/FS_WRITE——D40③ 同款访问点拦截）、
/// 8=InvalidArg（区块/长度非法）、9=Store（下层 store 错误，值 1 = store
/// 错误码）、10=ENAMETOOLONG。
pub mod vfs_protocol {
    // SDK 的 LS/STAT/READ/WRITE/MKDIR/RM 请求将 HPA 置零，路径与结果使用 PATH_OFF 和 DATA_OFF。
    // VFS 以实际发送者向 MM 查找工作块，物理地址只在服务内部传递。
    /// PM 代进程读取可执行文件时，READ 请求该字节保存授权主体 PID。
    /// 值为零或发送者不是 PM 时，VFS 按实际 IPC 发送者鉴权。
    pub const READ_FOR_PID_OFF: usize = 1;
    /// service-vfs 常驻虚拟文件系统服务固定 PID。
    pub const VFS_PID: usize = 6;
    /// vfs 平铺镜像在共享只读包缓存区的 VA（`0x8900_0000 + 0xE0_0000`；PM 启动时复制到可写池块运行）。
    pub const VFS_CACHE_VA: usize = 0x89E0_0000;
    /// vfs 镜像运行期复制上限（512 KiB；槽位 `0x89E0_0000..0x8A00_0000` 完整 2 MiB，
    /// flat 镜像只含 text/rodata/data，`.bss` 由 `entry.S` 清零）。
    pub const VFS_IMAGE_LEN: usize = 0x8_0000;
    const _: () = {
        assert!(VFS_CACHE_VA + VFS_IMAGE_LEN <= super::blk_protocol::RAMDISK_GPA_BASE);
        assert!(VFS_IMAGE_LEN <= super::store_protocol::MEGAPAGE);
        assert!(VFS_IMAGE_LEN % 8 == 0);
    };
    /// `service-vfs` 自有 2 MiB `HEAP_ARENA_VA` 物理块内的独立 VFS↔Store DMA 共享窗口：
    /// `[0x17_0000..0x1F_0000)`（512 KiB），彻底解耦客户端工作块 `[0..PATH_OFF)`，零客户端 `.text` 借用。
    pub const VFS_STORE_IO_OFF: usize = 0x17_0000;
    pub const VFS_STORE_IO_CAP: usize = 0x08_0000;
    /// LoreFS 单文件最大字节数（384 KiB，经 FastCDC 多块 CAS 去重存储，单次 RPC 分块流式读写）。
    pub const VFS_LORE_FILE_MAX: usize = 384 * 1024;
    /// LoreFS 目录树序列化最大字节数（256 KiB）。
    pub const VFS_LORE_TREE_MAX: usize = 256 * 1024;
    /// 客户端区块内主路径字节 offset。
    pub const PATH_OFF: usize = 0x1_4000;
    /// 客户端区块内目标路径字节 offset（供 `CMD_RENAME` 等双路径操作使用）。
    pub const PATH2_OFF: usize = 0x1_4200;
    /// 客户端区块内单次 RPC 数据帧/目录列表结果 offset。
    pub const DATA_OFF: usize = 0x1_8000;
    /// 单次 VFS RPC 传输帧字节上限（48,640 B；大文件通过偏移或有状态 `OpenFile` 描述符多帧流式传输）。
    pub const FS_CONTENT_MAX: usize = shared::app_fs::CAPACITY;
    const _: () = {
        assert!(VFS_LORE_FILE_MAX <= VFS_STORE_IO_CAP);
        assert!(VFS_LORE_TREE_MAX <= VFS_STORE_IO_CAP);
        assert!(PATH2_OFF + shared::app_fs::PATH_MAX <= DATA_OFF);
    };
    /// vfs 根内对客户端区块的瞬时映射 VA（vfs 根内空闲段）。
    pub const SCRATCH_VA: usize = 0x5000_0000;
    /// pm → vfs 的 go 魔数（payload[0..4]）。
    pub const GO_MAGIC: u32 = 0x4D00_0001;
    /// 服务自注册的进程 provider 名（"vfs " 的 u32 LE；D42 统一键空间）。
    pub const NAME_VFS: u32 = 0x2073_6676;
    // ---- 命令（payload[0]）----
    /// 目录列举（路径 → DATA 区 newline 分隔的名字行；kind 后缀 `/`）。
    pub const CMD_LS: u8 = shared::app_fs::LIST;
    /// 条目元数据（→ 值 0 = kind、值 1 = 文件字节数；目录 = 0）。
    /// FS-4：值 1 = 字节数。CLOCK-1：回复 payload[24..32] = mtime u64 LE
    ///（rdtime ticks；0 = 未知）。CLOCK-2：lorefs 树 reserved=1 带 mtime；
    /// tmpfs 写/mkdir 填。
    pub const CMD_STAT: u8 = 2;

    /// STAT 回复 `payload[24..32]` = mtime（rdtime ticks；短载荷 / 旧客户端 = 0）。
    pub fn stat_mtime(payload: &[u8]) -> u64 {
        if payload.len() < 32 {
            return 0;
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&payload[24..32]);
        u64::from_le_bytes(b)
    }
    /// 读文件（内容 → 客户端指定的 data_off；→ 值 0 = **本次返回字节数**）。
    /// FS_READ 拦截。编号 3 固化（Task FS-2 不改编号、不新命令）。
    ///
    /// 请求载荷（相对 Message.payload）：
    /// `[0]=3`、`[4..12]=客户端区块 HPA`、`[12..16]=path_off`、
    /// `[16..20]=path_len`、`[20..24]=data_off`、`[24..28]=data_len`
    /// （= 请求长度 L；0 = 读到 EOF）、`[28..32]=offset` u32 LE
    /// （旧客户端 `Message::new` 清零 = 0）。
    ///
    /// 兼容语义：
    /// - `offset=0 && len=0` → 整文件（**旧行为**；值 0 = 返回字节数）
    /// - `offset=N && len=0` → 从 N 到 EOF（`file_len.saturating_sub(N)`，
    ///   上限 [`FS_CONTENT_MAX`]）
    /// - `offset=N && len=L>0` → `min(L, remaining, FS_CONTENT_MAX)`
    /// - `offset > file_len` → Success + 0 字节（POSIX pread past EOF）
    /// - 目录 → EISDIR；ENOENT 等旧错误码不变
    /// - `len=0` 不得被 `data_len > FS_CONTENT_MAX` 守卫误杀；
    ///   `len>0 && len>FS_CONTENT_MAX` → InvalidArg
    ///
    /// WRITE 载荷 `[28..32]` 见 [`CMD_WRITE`]（Task FS-3）。服务端按 inode 偏移读取。
    pub const CMD_READ: u8 = shared::app_fs::READ;
    /// 写文件（DATA 区内容 + 长度）。FS_WRITE 拦截。
    ///
    /// 请求载荷同 READ；`[28..32]=offset` u32 LE（旧客户端清零 = 0）。
    ///
    /// - `offset=0` → **整文件覆盖**（旧行为；`data_len=0` = 空文件 / touch）
    /// - `offset=`[`WRITE_APPEND`]（`0xFFFF_FFFF`）→ 追加
    /// - `offset=N` → 从 N 起覆盖；`N > file_len` 零填空洞后写入
    /// - 结果长度 > [`FS_CONTENT_MAX`] → InvalidArg
    /// - 目录 → EISDIR；ENOENT 当 offset≠0 视为空文件再写（创建）
    ///
    /// 值 0 = 本次写入字节数。实现 = [`write_apply`]（lorefs/tmpfs 共用）。
    pub const CMD_WRITE: u8 = shared::app_fs::WRITE;
    /// CMD_WRITE 追加哨兵（payload[28..32]）。
    pub const WRITE_APPEND: u32 = 0xFFFF_FFFF;
    /// 建目录。FS_WRITE 拦截。
    pub const CMD_MKDIR: u8 = 5;
    /// 删文件（目录 → EISDIR）。FS_WRITE 拦截。
    pub const CMD_RM: u8 = 6;
    /// 快照（lorefs 根 = 分支 create + switch；与既有 snapshot 同源）。
    /// FS_WRITE 拦截。
    pub const CMD_SNAPSHOT: u8 = 7;
    /// 回滚（lorefs 根 = 分支 switch + 整树恢复）。FS_WRITE 拦截。
    pub const CMD_ROLLBACK: u8 = 8;
    /// 挂载表查询（无 cap 要求——公共元数据）。
    pub const CMD_MOUNTS: u8 = 9;
    /// shutdown（pm → vfs）：走 pm 退出协议（批准等待期间继续服务 1-9）。
    pub const CMD_SHUTDOWN: u8 = 10;
    /// 显式将当前 WorkspaceOverlay 的修改提交到本工作区的 Lore 卷。
    pub const CMD_COMMIT_OVERLAY: u8 = 11;
    /// O(1) 丢弃当前 WorkspaceOverlay 未提交增量，瞬时回退至基线快照。
    pub const CMD_DISCARD_OVERLAY: u8 = 12;
    /// 将指定分支的已发布快照按 `.lww`（Last-Write-Wins）规则并入当前 WorkspaceOverlay。
    pub const CMD_MERGE_BRANCH: u8 = 13;
    /// 查询当前 WorkspaceOverlay 状态（val0=dirty_count，val1=base_root 前缀，DATA_OFF=当前分支名）。
    pub const CMD_OVERLAY_STATUS: u8 = 14;
    /// PM → VFS：进程退出生命周期钩子（`[4..8]=pid`，`[8..12]=released_pkg_id`，0 表示未释放包私有 tmpfs），
    /// 确定性回收该进程名下全部打开文件描述符（`FdTable::close_pid`）及包易失 `RamFs`。
    pub const CMD_PROC_EXIT: u8 = 15;
    pub const CMD_RELEASE_PKG_TMP: u8 = CMD_PROC_EXIT;
    /// 列出活动分支（`offset=0`）或已回收分支（`offset=1`，去 `trash/` 前缀）。
    pub const CMD_LIST_BRANCHES: u8 = 16;
    /// W2：从模板分支初始化目标分支（`offset=mode`，DATA=`<tpl>\0<dst>\0<seed>`）。
    pub const CMD_INIT_TEMPLATE: u8 = 17;
    /// W3：基于当前 `WorkspaceOverlay::fork()` 派生子分支（保留父侧脏增量）。
    pub const CMD_FORK_CHILD: u8 = 18;
    /// W3：零拷贝 CAS 文件移交（DATA=`<src_branch>\0<src_path>\0<dst_path>`）。
    pub const CMD_HANDOFF_FILE: u8 = 19;
    /// W5：归档分支至只读 `/trash/<name>`。
    pub const CMD_TRASH_BRANCH: u8 = 20;
    /// W5：从 `/trash/<name>` 恢复至 `<dst>`（DATA=`<name>\0<dst>`）。
    pub const CMD_RESTORE_TRASH: u8 = 21;
    /// W5：永久清除 `/trash/<name>`（跨冷重启持久化）。
    pub const CMD_PURGE_TRASH: u8 = 22;
    /// D2：设置路径同步分类标记（`offset = SYNC_CLASS_*`，路径在 PATH_OFF）。
    pub const CMD_SET_SYNC_CLASS: u8 = shared::app_fs::SET_SYNC_CLASS;
    /// D2：查询路径生效同步分类（回复 val0 = `SYNC_CLASS_*`）。
    pub const CMD_GET_SYNC_CLASS: u8 = shared::app_fs::GET_SYNC_CLASS;
    /// D2：列出全部显式同步标记（DATA_OFF = `<sync|local-only> <path>\n`，val0=len，val1=count）。
    pub const CMD_LIST_SYNC_MARKERS: u8 = 25;
    /// D2：将分支导出为 `SOSARC\0\x01` 离线归档并写入 VFS 文件（DATA=`<branch>\0<dst_path>`）。
    pub const CMD_ARCHIVE_EXPORT: u8 = 26;
    /// D2：从 VFS 文件读取 `SOSARC\0\x01` 归档并校验导入至目标分支（DATA=`<src_path>\0<target_branch>`）。
    pub const CMD_ARCHIVE_IMPORT: u8 = 27;
    /// D3：将源分支相对基线分支的增量 CAS 导出为 `SOSDLT\0\x01` 并写入 VFS 文件（DATA=`<src>\0<base>\0<dst_path>`）。
    pub const CMD_SYNC_EXPORT_DELTA: u8 = 28;
    /// D3：从 VFS 文件读取 `SOSDLT\0\x01` 增量包并导入至目标分支或只读 `shadow/<name>`（DATA=`<src_path>\0<target_branch>`）。
    pub const CMD_SYNC_IMPORT_DELTA: u8 = 29;
    /// D3：删除只读影子分支 `shadow/<name>`。
    pub const CMD_DROP_SHADOW: u8 = 30;
    /// D3 跨 VM 增量同步：为指定分支（空路径=当前分支）构建 `SyncAdvertisement` 写入 `DATA_OFF`（需 `CAP_FS_READ`；val0=bytes_len, val1=excluded_files）。
    pub const CMD_SYNC_ADV_BUILD: u8 = 31;
    /// D3 跨 VM 增量同步：从 `DATA_OFF` 读取 `SyncAdvertisement` 并覆写 `WantList`（需 `CAP_FS_READ`；val0=bytes_len, val1=missing_count）。
    pub const CMD_SYNC_WANT_BUILD: u8 = 32;
    /// D3 跨 VM 增量同步：从 `DATA_OFF` 读取 `WantList` 为指定分支（空路径=当前分支）构建 `SOSDLT\0\x01` 增量包（需 `CAP_FS_READ`；val0=bytes_len, val1=wanted_objects）。
    pub const CMD_SYNC_DELTA_FROM_WANT: u8 = 33;
    /// D3 跨 VM 增量同步：直接从 `DATA_OFF` 读取原始 `SOSDLT\0\x01` 增量包校验并导入至目标分支或 `shadow/<peer>`（需 `CAP_FS_WRITE`；val0=imported_new, val1=skipped_existing）。
    pub const CMD_SYNC_APPLY_RAW_DELTA: u8 = 34;
    /// Mark-and-Sweep CAS 垃圾回收与崩溃安全双区压缩透传（需 `CAP_FS_WRITE`）。
    pub const CMD_GC_COMPACT: u8 = 35;
    /// 查询 Lore 卷动态容量与双区使用率透传（需 `CAP_FS_READ`）。
    pub const CMD_VOLUME_USAGE: u8 = 36;
    /// ADR-T1：读取当前分支已提交的 Workspace Base 环境快照（`/pkg/@env` `SENV\x01`；
    /// 未初始化时返回 `revision = 0` 与默认规范基线字节）。
    /// 回复：`val0 = bytes_len`, `val1 = revision as u64`，规范字节写入 `DATA_OFF`。
    pub const CMD_WS_ENV_LOAD: u8 = 37;
    /// ADR-T1：按 `offset = expected_rev` CAS 原子提交 Workspace Base 环境快照至 `/pkg/@env`
    /// （仅更新当前分支 `base_root` 中的 `/pkg/@env`，保留 `WorkspaceOverlay` 内未提交用户脏文件）。
    /// 回复：成功 `val0 = new_rev`, `val1 = var_count`；版本冲突返回 `ERR_ENV_CONFLICT` 且 `val1 = actual_rev`。
    pub const CMD_WS_ENV_COMMIT: u8 = 38;

    // ---- 解耦五对象 VFS 有状态文件句柄（OpenFile / FdTable）与完整命名空间原语 ----
    /// 打开文件句柄（`[28..32] = VFS_OPEN_*`，回复 `val0 = fd`, `val1 = file_size`）。
    pub const CMD_OPEN: u8 = 39;
    /// 关闭文件句柄（`[12..16] = fd`）。
    pub const CMD_CLOSE: u8 = 40;
    /// 从打开文件句柄当前游标读取并推进游标（`[12..16]=fd, [20..24]=data_off, [24..28]=len`，回复 `val0=read_len, val1=new_offset`）。
    pub const CMD_FD_READ: u8 = 41;
    /// 向打开文件句柄当前游标（或 `O_APPEND` EOF）写入并推进游标（`[12..16]=fd, [20..24]=data_off, [24..28]=len`，回复 `val0=written, val1=new_offset`）。
    pub const CMD_FD_WRITE: u8 = 42;
    /// 移动打开文件句柄游标（`[12..16]=fd, [16..24]=delta i64 LE, [24..28]=whence`，回复 `val0=new_offset`）。
    pub const CMD_FD_SEEK: u8 = 43;
    /// 查询打开文件句柄元数据（`[12..16]=fd`，回复 `val0=kind, val1=size, [24..32]=mtime`）。
    pub const CMD_FD_STAT: u8 = 44;
    /// 截断/扩展打开文件句柄（`[12..16]=fd, [16..24]=new_size u64 LE`）。
    pub const CMD_FD_TRUNCATE: u8 = 45;
    /// 同挂载内原子重命名/移动（`[12..16]=src_off, [16..20]=src_len, [20..24]=dst_off, [24..28]=dst_len`；跨挂载返回 `ERR_XDEV`）。
    pub const CMD_RENAME: u8 = 46;
    /// 严格删除空目录（POSIX `rmdir`：普通文件返回 `ERR_NOTDIR`，非空目录返回 `ERR_NOTEMPTY`）。
    pub const CMD_RMDIR: u8 = 47;
    /// 严格删除非目录文件（POSIX `unlink`：任意目录均返回 `ERR_ISDIR`）。
    pub const CMD_UNLINK: u8 = 48;
    /// 按路径调整普通文件长度（`[28..32]=new_size u32 LE`）。
    pub const CMD_TRUNCATE: u8 = 49;
    /// 查询路径所属挂载 SuperBlock 的实时 `StatFs`（`DATA_OFF` 写入 64B `VfsStatFsWire`，回复 `val0=blocks, val1=bfree`）。
    pub const CMD_STATFS: u8 = 50;
    /// E3 `oci-erofs -> Lore CAS`：流式摄取 1..=8 层 OCI Tar 为 `.ocim` 清单并簇级去重落入 `Lore CAS`（需 `CAP_FS_READ | CAP_FS_WRITE`）。
    pub const CMD_OCI_INGEST: u8 = 51;
    /// E3 `oci-erofs -> Lore CAS`：校验 `.ocim` 镜像头并列出指定内部目录或节点元数据（需 `CAP_FS_READ`）。
    pub const CMD_OCI_INSPECT: u8 = 52;
    /// E3 `oci-erofs -> Lore CAS`：按需解压并稀疏流式读取 `.ocim` 内部普通文件切片（需 `CAP_FS_READ`）。
    pub const CMD_OCI_CAT: u8 = 53;
    /// 受控运行时动态挂载（`/mnt/<name>` `ramfs` 或 `SubtreeFs` bind-mount，以及 `/mnt/disk` `ro`/`rw` 重挂；需顶层 `CAP_FS_WRITE`）。
    pub const CMD_MOUNT: u8 = 54;
    /// 受控运行时动态卸载（有活跃打开 FD 时拒绝并返回 `ERR_NOTEMPTY`；需顶层 `CAP_FS_WRITE`）。
    pub const CMD_UMOUNT: u8 = 55;
    /// 查询当前工作区活跃运行时动态挂载表（写入 `DATA_OFF`，需 `CAP_FS_READ`）。
    pub const CMD_LIST_MOUNTS: u8 = 56;

    // ---- `CMD_MOUNT` 选项位（编码于 `io_off`）----
    pub const MOUNT_OPT_BIND: u32 = 1 << 0;
    pub const MOUNT_OPT_RDONLY: u32 = 1 << 1;
    pub const MOUNT_OPT_DISK: u32 = 1 << 2;

    // ---- `CMD_OCI_INGEST` 标志位（编码于 `io_off`）----
    pub const OCI_INGEST_LZ4: u32 = 1 << 0;
    pub const OCI_INGEST_USRMERGE: u32 = 1 << 1;
    pub const OCI_INGEST_INJECT_ETC: u32 = 1 << 2;
    pub const OCI_INGEST_SKIP_EXISTING: u32 = 1 << 3;

    // ---- `CMD_OPEN` 标志位（与 `fs::vfs::OpenFlags` 位布局严格 1:1 对齐）----
    pub const VFS_OPEN_RDONLY: u32 = 1 << 0;
    pub const VFS_OPEN_WRONLY: u32 = 1 << 1;
    pub const VFS_OPEN_RDWR: u32 = VFS_OPEN_RDONLY | VFS_OPEN_WRONLY;
    pub const VFS_OPEN_CREAT: u32 = 1 << 2;
    pub const VFS_OPEN_EXCL: u32 = 1 << 3;
    pub const VFS_OPEN_TRUNC: u32 = 1 << 4;
    pub const VFS_OPEN_APPEND: u32 = 1 << 5;
    pub const VFS_OPEN_DIRECTORY: u32 = 1 << 6;

    // ---- `CMD_FD_SEEK` 基准常量 ----
    pub const VFS_SEEK_SET: u32 = 0;
    pub const VFS_SEEK_CUR: u32 = 1;
    pub const VFS_SEEK_END: u32 = 2;

    pub use super::store_protocol::{
        decode_gc_compact_reply, decode_volume_usage_reply, encode_gc_compact_reply,
        encode_volume_usage_reply, GcCompactInfo, VolumeUsageInfo,
    };
    // ---- 错误码 ----
    pub const ERR_SUCCESS: u32 = 0;
    pub const ERR_NOENT: u32 = 1;
    pub const ERR_ISDIR: u32 = 2;
    pub const ERR_NOTDIR: u32 = 3;
    pub const ERR_EXISTS: u32 = 4;
    pub const ERR_NOSPC: u32 = shared::app_fs::NO_SPACE;
    pub const ERR_BADPATH: u32 = shared::app_fs::BAD_PATH;
    /// pm cap_query → CapDenied 或超出受限包 7 根命名空间围栏。
    pub const ERR_CAP_DENIED: u32 = 7;
    pub const ERR_INVALID_ARG: u32 = shared::app_fs::INVALID;
    /// 下层存储后端 I/O 错误。
    pub const ERR_STORE: u32 = 9;
    pub const ERR_NAMETOOLONG: u32 = shared::app_fs::NAME_TOO_LONG;
    /// 只读 SuperBlock 或只读挂载（`EROFS`）。
    pub const ERR_ROFS: u32 = 11;
    /// Workspace Base 环境快照 CAS 版本号不匹配（`val1` 返回当前真实 `revision`）。
    pub const ERR_ENV_CONFLICT: u32 = 12;
    /// 目录非空（`ENOTEMPTY`）。
    pub const ERR_NOTEMPTY: u32 = 13;
    /// 跨挂载点 / 跨 SuperBlock 重命名（`EXDEV`）。
    pub const ERR_XDEV: u32 = 14;
    /// 无效文件描述符或读写访问模式不匹配（`EBADF`）。
    pub const ERR_BADF: u32 = 15;
    /// 进程打开文件描述符表已满（`EMFILE`）。
    pub const ERR_MFILE: u32 = 16;

    // ---- 挂载类型标识 ----
    pub const MOUNT_ROOT: &str = "lorefs";
    pub const MOUNT_TMP: &str = "tmpfs";
    pub const MOUNT_DISK: &str = "fat32";
    pub const MOUNT_TRASH: &str = "lore-ro";
    pub const MOUNT_SHADOW: &str = "lore-ro";

    /// `CMD_STATFS` 固定 64 字节线编码结构（写入客户端 `DATA_OFF`）。
    pub const STATFS_WIRE_LEN: usize = 64;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct VfsStatFsWire {
        pub fs_type: [u8; 16],
        pub fs_type_len: u8,
        pub bsize: u32,
        pub flags: u32,
        pub namelen: u32,
        pub blocks: u64,
        pub bfree: u64,
        pub bavail: u64,
        pub files: u64,
        pub ffree: u64,
    }

    impl VfsStatFsWire {
        pub fn from_parts(
            fs_type_str: &str,
            bsize: u32,
            flags: u32,
            namelen: u32,
            blocks: u64,
            bfree: u64,
            bavail: u64,
            files: u64,
            ffree: u64,
        ) -> Self {
            let mut fs_type = [0u8; 16];
            let take = fs_type_str.len().min(16);
            fs_type[..take].copy_from_slice(&fs_type_str.as_bytes()[..take]);
            Self {
                fs_type,
                fs_type_len: take as u8,
                bsize,
                flags,
                namelen,
                blocks,
                bfree,
                bavail,
                files,
                ffree,
            }
        }

        pub fn fs_type_str(&self) -> &str {
            let n = (self.fs_type_len as usize).min(16);
            core::str::from_utf8(&self.fs_type[..n]).unwrap_or("")
        }

        pub fn encode(&self, out: &mut [u8; STATFS_WIRE_LEN]) {
            *out = [0u8; STATFS_WIRE_LEN];
            out[0..16].copy_from_slice(&self.fs_type);
            out[16] = self.fs_type_len;
            out[20..24].copy_from_slice(&self.bsize.to_le_bytes());
            out[24..28].copy_from_slice(&self.flags.to_le_bytes());
            out[28..32].copy_from_slice(&self.namelen.to_le_bytes());
            out[32..40].copy_from_slice(&self.blocks.to_le_bytes());
            out[40..48].copy_from_slice(&self.bfree.to_le_bytes());
            out[48..56].copy_from_slice(&self.bavail.to_le_bytes());
            out[56..60].copy_from_slice(&(self.files.min(u32::MAX as u64) as u32).to_le_bytes());
            out[60..64].copy_from_slice(&(self.ffree.min(u32::MAX as u64) as u32).to_le_bytes());
        }

        pub fn decode(raw: &[u8]) -> Option<Self> {
            if raw.len() < STATFS_WIRE_LEN {
                return None;
            }
            let mut fs_type = [0u8; 16];
            fs_type.copy_from_slice(&raw[0..16]);
            let fs_type_len = raw[16].min(16);
            Some(Self {
                fs_type,
                fs_type_len,
                bsize: u32::from_le_bytes(raw[20..24].try_into().ok()?),
                flags: u32::from_le_bytes(raw[24..28].try_into().ok()?),
                namelen: u32::from_le_bytes(raw[28..32].try_into().ok()?),
                blocks: u64::from_le_bytes(raw[32..40].try_into().ok()?),
                bfree: u64::from_le_bytes(raw[40..48].try_into().ok()?),
                bavail: u64::from_le_bytes(raw[48..56].try_into().ok()?),
                files: u32::from_le_bytes(raw[56..60].try_into().ok()?) as u64,
                ffree: u32::from_le_bytes(raw[60..64].try_into().ok()?) as u64,
            })
        }
    }

    /// 已通过长度校验的 READ 请求所需的后端缓冲；整文件请求（`offset=0 && len=0`）多探 1 字节以检测超单帧上限。
    pub fn read_buffer_len(offset: u32, len: u32) -> usize {
        match (offset, len) {
            (0, 0) => FS_CONTENT_MAX + 1,
            (_, 0) => FS_CONTENT_MAX,
            (_, len) => len as usize,
        }
    }
}

/// VU ecall 封装（编号/语义见 shared/ 契约；内核在 sepc+4 后恢复）。
/// 仅 riscv64 目标编译（含 ecall 内联汇编；host 测试构建不引用本模块）。
///
/// **FS-1 契约修正（2026-08-16，coder 实测根因）**：全部 asm! 声明
/// `out("t1") _`（clobber 声明——asm! 语法以虚拟输出寄存器表达）——内核 trap 入口（sos-kernel entry.S）在保存进程 t1
/// **之前**先用 t1 判断 trap 来源（csrr t1, sepc）→ 进程 t1 被覆盖为 0
/// 并随上下文恢复（既存内核缺陷，Task C 时期；历史从未暴露 = 寄存器
/// 分配碰巧）。本模块旧 asm! 未声明 clobber → LLVM 合法地把常量地址
/// 放进 t1 跨 ecall 复用；service-shell 的新文件命令代码布局变化后暴露：
/// ecall 后以 t1=0 读地址 0x28 → fatal scause=13（实测 stval=0x28）。
/// clobber 声明使 LLVM 在每次 ecall 后重载 t1——**语义零变化**（syscall
/// 编号/参数/错误码不动），全部 bin 重编译，代码生成与内核实际行为对齐。
/// 注：内核 entry.S 的保存顺序修复属 sos-kernel（Task C owned）范围，
/// 本任务不改（规格 Reject ①）——服务侧以契约声明修正覆盖。
#[cfg(target_arch = "riscv64")]
pub mod syscall {
    use core::arch::asm;
    // 债务门按“命中行”追踪旧 ABI；在 C7 整体删除前保持这个冻结集合为单行。
    #[rustfmt::skip]
    use shared::{Error, Message, SYSCALL_GETCHAR, SYSCALL_IPC_RECV, SYSCALL_IPC_SEND, SYSCALL_PROCESS_CREATE, SYSCALL_PROCESS_EXIT, SYSCALL_PRINT, SYSCALL_TIME, SYSCALL_WATCH, SYSCALL_WORKSPACE, SYSCALL_YIELD};

    pub use shared::error_from_code as err_of;

    /// 打印一个字符（SYSCALL_PRINT）。
    #[inline]
    pub fn putchar(c: u8) {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_PRINT,
                in("a0") c as usize,
                options(nostack, preserves_flags), out("t1") _
            );
        }
    }

    /// 主动让出 CPU（SYSCALL_YIELD，a0 = 0：立即轮转不休眠）。
    #[inline]
    pub fn yield_now() {
        unsafe {
            asm!(
                "ecall",
                in("a0") 0usize,
                in("a7") SYSCALL_YIELD,
                options(nostack, preserves_flags), out("t1") _
            );
        }
    }

    /// 显式空闲让出 CPU（SYSCALL_YIELD，a0 = max_ticks > 0）：若无其他立即可运行进程，
    /// 内核在 VS 态以 `wfi` 低功耗休眠至多 `max_ticks`（钳位至 1ms..40ms @ 10MHz）。
    #[inline]
    pub fn yield_wait(max_ticks: u64) {
        unsafe {
            asm!(
                "ecall",
                in("a0") max_ticks as usize,
                in("a7") SYSCALL_YIELD,
                options(nostack, preserves_flags), out("t1") _
            );
        }
    }

    /// IPC 发送（SYSCALL_IPC_SEND）：a0=接收方 pid、a1=消息指针。
    /// 返回结构化 Error（InvalidPid/QueueFull/Success）。
    #[inline]
    pub fn ipc_send(recver: usize, msg: *const Message) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") recver => err,
                in("a1") msg,
                in("a7") SYSCALL_IPC_SEND,
                options(preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// IPC 接收（SYSCALL_IPC_RECV）：a0=消息指针。空队列 → 进程 Blocked
    /// （调度器跳过），消息投递时唤醒并回填，a0=Success。
    #[inline]
    pub fn ipc_recv(msg: *mut Message) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") msg => err,
                in("a7") SYSCALL_IPC_RECV,
                options(preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 创建进程（SYSCALL_PROCESS_CREATE）：a0=镜像 HPA、a1=大小、a2=目标 VA。
    /// 成功 (Error::Success, 新 pid)；失败 (具体错误码, 0)。
    #[inline]
    pub fn process_create(hpa: usize, size: usize, va: usize) -> (Error, usize) {
        let (err, pid): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") hpa => err,
                inlateout("a1") size => pid,
                in("a2") va,
                in("a7") SYSCALL_PROCESS_CREATE,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), pid)
    }

    /// 区块映射（SYSCALL_MAP_BLOCK）：a0=pid、a1=VA、a2=GPA、a3=perm。
    #[inline]
    pub fn map_block(pid: usize, va: usize, gpa: usize, perm: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a2") gpa,
                in("a3") perm,
                in("a7") shared::SYSCALL_MAP_BLOCK,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 区块解除映射（SYSCALL_UNMAP_BLOCK）：a0=pid、a1=VA。
    #[inline]
    pub fn unmap_block(pid: usize, va: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a7") shared::SYSCALL_UNMAP_BLOCK,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 4KiB 细粒度页映射（SYSCALL_MAP_PAGE，强制硬件 W^X）：a0=pid、a1=VA、a2=GPA、a3=perm。
    #[inline]
    pub fn map_page(pid: usize, va: usize, gpa: usize, perm: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a2") gpa,
                in("a3") perm,
                in("a7") shared::SYSCALL_MAP_PAGE,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 4KiB 细粒度页解映射（SYSCALL_UNMAP_PAGE）：a0=pid、a1=VA。
    #[inline]
    pub fn unmap_page(pid: usize, va: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a7") shared::SYSCALL_UNMAP_PAGE,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 启动已完成 4KiB 段/栈装载的 Suspended 进程（SYSCALL_PROCESS_START）：a0=pid、a1=entry_va、a2=user_sp。
    #[inline]
    pub fn process_start(pid: usize, entry_va: usize, user_sp: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") entry_va,
                in("a2") user_sp,
                in("a7") shared::SYSCALL_PROCESS_START,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 中止并回收处于 Suspended 装配态的进程（SYSCALL_PROCESS_ABORT）：a0=pid。
    #[inline]
    pub fn process_abort(pid: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a7") shared::SYSCALL_PROCESS_ABORT,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 缺页挂起回复（SYSCALL_FAULT_REPLY，需 `KCAP_PROC`）：a0=target_pid、a1=action(`FAULT_ACTION_RESUME`/`FAULT_ACTION_KILL`)。
    #[inline]
    pub fn fault_reply(pid: usize, action: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") action,
                in("a7") shared::SYSCALL_FAULT_REPLY,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 读取目标进程内核低开销遥测计数（SYSCALL_PROC_METRICS，需 `KCAP_PROC`）：
    /// a0=target_pid、a1=`*mut u64`（写入 5×u64：`[ipc_sent, ipc_recv, ipc_bytes, syscalls, page_faults]`）。
    /// 返回 `(Error, state_code)`。
    #[inline]
    pub fn proc_metrics(pid: usize, out: *mut u64) -> (Error, usize) {
        let (err, state): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                inlateout("a1") out as usize => state,
                in("a7") shared::SYSCALL_PROC_METRICS,
                options(preserves_flags), out("t1") _
            );
        }
        (err_of(err), state)
    }

    /// 写入内核/系统服务 `dmesg` 日志（SYSCALL_KLOG，仅限 `pid < SHELL_PID` 的系统服务，普通应用返回 `CapDenied`）。
    #[inline]
    pub fn klog(bytes: &[u8]) -> Error {
        if bytes.is_empty() {
            return Error::Success;
        }
        for chunk in bytes.chunks(4096) {
            let err: usize;
            unsafe {
                asm!(
                    "ecall",
                    inlateout("a0") chunk.as_ptr() as usize => err,
                    in("a1") chunk.len(),
                    in("a7") shared::SYSCALL_KLOG,
                    options(preserves_flags), out("t1") _
                );
            }
            let e = err_of(err);
            if e != Error::Success {
                return e;
            }
        }
        Error::Success
    }

    /// 查询或调节目标进程注意力权重（`SYSCALL_PROC_ATTENTION = 24`，需 `KCAP_PROC`）：
    /// `weight == 0` 查询生效权重，`1..=10_000` 设置基础权重；返回 `(Error, eff_weight)`。
    #[inline]
    pub fn proc_attention(pid: usize, weight: usize) -> (Error, usize) {
        let (err, eff): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                inlateout("a1") weight => eff,
                in("a7") shared::SYSCALL_PROC_ATTENTION,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), eff)
    }

    /// 创建内核流式环形管道（`SYSCALL_PIPE = 25`, `PIPE_OP_CREATE`，需 `KCAP_PROC`）：
    /// 绑定 `(reader_pid, writer_pid)`，返回 `(Error, pipe_id)`（`1..=MAX_PIPES`）。
    #[inline]
    pub fn pipe_create(reader_pid: usize, writer_pid: usize) -> (Error, usize) {
        let (err, pipe_id): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::PIPE_OP_CREATE as usize => err,
                inlateout("a1") reader_pid => pipe_id,
                in("a2") writer_pid,
                in("a7") shared::SYSCALL_PIPE,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), pipe_id)
    }

    /// 从内核流式管道阻塞读取至 `dst`（`SYSCALL_PIPE = 25`, `PIPE_OP_READ`）：
    /// 返回 `(Error, bytes_read)`；`0` 表示写端已全部关闭且缓冲排空（EOF）。
    #[inline]
    pub fn pipe_read(pipe_id: usize, dst: &mut [u8]) -> (Error, usize) {
        let (err, count): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::PIPE_OP_READ as usize => err,
                inlateout("a1") pipe_id => count,
                in("a2") dst.as_mut_ptr() as usize,
                in("a3") dst.len(),
                in("a7") shared::SYSCALL_PIPE,
                options(preserves_flags), out("t1") _
            );
        }
        (err_of(err), count)
    }

    /// 向内核流式管道阻塞写入 `src`（`SYSCALL_PIPE = 25`, `PIPE_OP_WRITE`）：
    /// 返回 `(Error, bytes_written)`；所有读端已关闭时返回 `(Error::BrokenPipe, 0)`。
    #[inline]
    pub fn pipe_write(pipe_id: usize, src: &[u8]) -> (Error, usize) {
        let (err, count): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::PIPE_OP_WRITE as usize => err,
                inlateout("a1") pipe_id => count,
                in("a2") src.as_ptr() as usize,
                in("a3") src.len(),
                in("a7") shared::SYSCALL_PIPE,
                options(preserves_flags), out("t1") _
            );
        }
        (err_of(err), count)
    }

    /// 关闭内核流式管道的一端（`SYSCALL_PIPE = 25`, `PIPE_OP_CLOSE`）。
    #[inline]
    pub fn pipe_close(pipe_id: usize, end: u32) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::PIPE_OP_CLOSE as usize => err,
                in("a1") pipe_id,
                in("a2") end as usize,
                in("a7") shared::SYSCALL_PIPE,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 铸造指向存活目标进程的防 ABA 能力句柄（SYSCALL_HANDLE_MINT）：a0=target_pid、a1=rights。
    #[inline]
    pub fn handle_mint(target_pid: usize, rights: usize) -> (Error, usize) {
        let (err, slot): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") target_pid => err,
                inlateout("a1") rights => slot,
                in("a7") shared::SYSCALL_HANDLE_MINT,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), slot)
    }

    /// 经能力句柄发送 IPC（SYSCALL_HANDLE_SEND）：a0=handle_slot、a1=消息指针（null 时执行同代存活探测）。
    #[inline]
    pub fn handle_send(handle_slot: usize, msg: *const Message) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") handle_slot => err,
                in("a1") msg,
                in("a7") shared::SYSCALL_HANDLE_SEND,
                options(preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 单调收窄权限转授能力句柄（SYSCALL_HANDLE_GRANT）：a0=handle_slot、a1=dst_pid、a2=new_rights。
    #[inline]
    pub fn handle_grant(handle_slot: usize, dst_pid: usize, new_rights: usize) -> (Error, usize) {
        let (err, dst_slot): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") handle_slot => err,
                inlateout("a1") dst_pid => dst_slot,
                in("a2") new_rights,
                in("a7") shared::SYSCALL_HANDLE_GRANT,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), dst_slot)
    }

    /// 释放本进程能力句柄槽（SYSCALL_HANDLE_DROP）：a0=handle_slot。
    #[inline]
    pub fn handle_drop(handle_slot: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") handle_slot => err,
                in("a7") shared::SYSCALL_HANDLE_DROP,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 退出当前进程（SYSCALL_PROCESS_EXIT）：槽释放、独立根销毁、队列槽
    /// 归还内核池。不返回。
    #[inline]
    pub fn process_exit() -> ! {
        process_exit_with_status(0)
    }

    #[inline]
    pub fn process_exit_with_status(status: u32) -> ! {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_PROCESS_EXIT,
                in("a0") status as usize,
                options(noreturn)
            );
        }
    }

    /// 死亡观察注册/清除（SYSCALL_WATCH，F1b D43 + 用户裁决 2026-08-14）：
    /// a0 = 被观察 pid、a1 = op（WATCH_OP_REGISTER 注册 / WATCH_OP_CLEAR
    /// 清除），watcher = 调用者自身。清除仅在现有 watcher == 调用者时生效
    /// （第三方 → InvalidArg；无 watcher → 幂等 Success）。返回结构化 Error
    /// （Success / InvalidPid = pid 不存在或已退出 / InvalidArg = op 非法
    /// 或第三方 watcher 清除）。被观察进程死亡转换时内核向本进程投递死亡
    /// 记录（sender = 死亡 pid、payload = MAGIC_DEATH + DeathCause，见
    /// shared/ 契约）。
    #[inline]
    pub fn watch(pid: usize, op: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") op,
                in("a7") SYSCALL_WATCH,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 读 mtime（SYSCALL_TIME，Task G D45 时限语义的时钟源）：内核转发
    /// rdtime，返回完整 u64（a0=低 32 位、a1=高 32 位，见 shared/ 契约）。
    /// VU 进程不可直接执行 rdtime（VS 的 scounteren 未使能 TM → 非法指令
    /// 死亡转换），cap 时限检查一律经本封装。
    #[inline]
    pub fn time() -> u64 {
        let lo: usize;
        let hi: usize;
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_TIME,
                lateout("a0") lo,
                lateout("a1") hi,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (lo as u64 & 0xFFFF_FFFF) | ((hi as u64) << 32)
    }

    /// 控制台输入（SYSCALL_GETCHAR，Task J D47 非阻塞语义）：内核经 VS
    /// ecall a7=2 转发 HS→M rustsbi（固件补丁非阻塞——有数据返回字符、
    /// 无数据返回 -1），内核把 -1 映射为 NoData、字符映射为
    /// (Success, a1=字符)。返回 (Error, 字符)；字符仅在 Success 时有效。
    /// 内核不缓存：轮询节奏（NoData → yield）由调用方（shell 读行循环）负责。
    #[inline]
    pub fn getchar() -> (Error, u8) {
        let err: usize;
        let ch: usize;
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_GETCHAR,
                lateout("a0") err,
                lateout("a1") ch,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), ch as u8)
    }

    /// Workspace 标量控制操作（详情见 shared::SYSCALL_WORKSPACE）。
    #[inline]
    pub fn workspace(op: usize, id: usize, reserved: usize) -> (Error, usize) {
        workspace_regs(op, id, &mut [reserved, 0, 0, 0])
    }

    /// Workspace 三参数控制操作（如 `WS_OP_SET_NAME(ws_id, lo, hi)`）。
    #[inline]
    pub fn workspace3(op: usize, arg0: usize, arg1: usize, arg2: usize) -> (Error, usize) {
        workspace_regs(op, arg0, &mut [arg1, arg2, 0, 0])
    }

    /// 只读查询指定 Workspace 自定义名称（写入 `out` 并返回长度；未命名或失败返回 0）。
    pub fn ws_get_name(ws_id: usize, out: &mut [u8; 16]) -> usize {
        let (e0, lo) = workspace(shared::WS_OP_GET_NAME as usize, ws_id, 0);
        if e0 != Error::Success || lo == 0 {
            return 0;
        }
        let (e1, hi) = workspace(shared::WS_OP_GET_NAME as usize, ws_id, 1);
        if e1 != Error::Success {
            return 0;
        }
        out[0..8].copy_from_slice(&(lo as u64).to_le_bytes());
        out[8..16].copy_from_slice(&(hi as u64).to_le_bytes());
        out.iter().position(|&b| b == 0).unwrap_or(16)
    }

    /// 查询当前进程所在 Workspace 的 ID（失败时保守返回 `u32::MAX` 以默认拒绝租户可见性）。
    #[inline]
    pub fn my_ws_id() -> u32 {
        let (err, data) = workspace(shared::WS_OP_SELF as usize, 0, 0);
        if err == Error::Success {
            (data & 0xFF) as u32
        } else {
            u32::MAX
        }
    }

    /// 发送完整的 1 至 32 字节。目标邮箱已满时返回 QueueFull。
    pub fn ws_send(dst: u8, bytes: &[u8]) -> Result<(), Error> {
        if !(1..=shared::WS_FRAME_MAX).contains(&bytes.len()) {
            return Err(Error::InvalidArg);
        }
        let mut words = [0; 4];
        for (word, chunk) in words.iter_mut().zip(bytes.chunks(8)) {
            let mut le = [0; 8];
            le[..chunk.len()].copy_from_slice(chunk);
            *word = usize::from_le_bytes(le);
        }
        let meta = usize::from(dst) | (bytes.len() << 8);
        let (err, _) = workspace_regs(shared::WS_OP_CHAN_SEND as usize, meta, &mut words);
        if err == Error::Success { Ok(()) } else { Err(err) }
    }

    /// 从当前 Workspace 的邮箱非阻塞取一帧，仅写入有效字节。
    pub fn ws_recv(out: &mut [u8; shared::WS_FRAME_MAX]) -> Result<(u8, usize), Error> {
        let mut words = [0; 4];
        let (err, meta) = workspace_regs(shared::WS_OP_CHAN_RECV as usize, 0, &mut words);
        if err != Error::Success {
            return Err(err);
        }
        let len = meta >> 8;
        if !(1..=shared::WS_FRAME_MAX).contains(&len) {
            return Err(Error::InvalidArg);
        }
        for (dst, word) in out[..len].chunks_mut(8).zip(words) {
            dst.copy_from_slice(&word.to_le_bytes()[..dst.len()]);
        }
        Ok((meta as u8, len))
    }

    /// 将外部中断 `irq` 绑定或解绑至 `target_pid`（`SYSCALL_IRQ`, `IRQ_OP_BIND`，需 `KCAP_DEV_MAP`）。
    #[inline]
    pub fn irq_bind(irq: usize, target_pid: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::IRQ_OP_BIND as usize => err,
                in("a1") irq,
                in("a2") target_pid,
                in("a7") shared::SYSCALL_IRQ,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 阻塞等待已绑定的外部中断 `irq`（`SYSCALL_IRQ`, `IRQ_OP_WAIT`；超时返回 `(Error::NoData, 0)`）。
    #[inline]
    pub fn irq_wait(irq: usize, timeout_ticks: u64) -> (Error, usize) {
        let (err, count): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::IRQ_OP_WAIT as usize => err,
                inlateout("a1") irq => count,
                in("a2") timeout_ticks as usize,
                in("a7") shared::SYSCALL_IRQ,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), count)
    }

    /// 确认已处理的外部中断 `irq` 并解除 PLIC 遮罩（`SYSCALL_IRQ`, `IRQ_OP_ACK`）。
    #[inline]
    pub fn irq_ack(irq: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::IRQ_OP_ACK as usize => err,
                in("a1") irq,
                in("a2") 0usize,
                in("a7") shared::SYSCALL_IRQ,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 查询 FDT 平台设备摘要（`WS_OP_DEV_INFO`, `DEV_QUERY_SUMMARY`，需 `KCAP_PROC`）。
    pub fn dev_info_summary() -> Result<shared::dev_info::DevSummary, Error> {
        let (err, raw) = workspace(
            shared::WS_OP_DEV_INFO as usize,
            shared::dev_info::DEV_QUERY_SUMMARY,
            0,
        );
        if err == Error::Success {
            Ok(shared::dev_info::DevSummary::unpack(raw as u64))
        } else {
            Err(err)
        }
    }

    /// 查询第 `idx` 个平台硬件设备详情与实时 PLIC 中断计数（`WS_OP_DEV_INFO`）。
    pub fn dev_info_entry(idx: usize) -> Result<shared::dev_info::DevEntryInfo, Error> {
        let (e0, w0) = workspace(
            shared::WS_OP_DEV_INFO as usize,
            shared::dev_info::DEV_QUERY_WORD0_BASE | (idx & 0xFF),
            0,
        );
        if e0 != Error::Success {
            return Err(e0);
        }
        let (e1, w1) = workspace(
            shared::WS_OP_DEV_INFO as usize,
            shared::dev_info::DEV_QUERY_WORD1_BASE | (idx & 0xFF),
            0,
        );
        if e1 != Error::Success {
            return Err(e1);
        }
        Ok(shared::dev_info::DevEntryInfo::unpack(w0 as u64, w1 as u64))
    }

    /// 查询指定 Workspace 在 FDT 设备表中的 VirtIO-blk/VirtIO-net 分配索引（`WS_OP_DEV_INFO`）。
    pub fn dev_info_ws_assign(ws_id: usize) -> Result<shared::dev_info::WsDevAssign, Error> {
        let (err, raw) = workspace(
            shared::WS_OP_DEV_INFO as usize,
            shared::dev_info::DEV_QUERY_WS_ASSIGN_BASE | (ws_id & 0xFF),
            0,
        );
        if err == Error::Success {
            Ok(shared::dev_info::WsDevAssign::unpack(raw as u64))
        } else {
            Err(err)
        }
    }

    /// ADR-T10：在当前进程内派生 1:1 抢占式内核子线程（`SYSCALL_THREAD = 27`, `THREAD_OP_SPAWN`）。
    /// `flags_and_isa = flags | ((isa_tag as usize) << 8)`；成功返回 `(Error::Success, packed_tref)`。
    #[inline]
    pub fn thread_spawn(
        entry_va: usize,
        stack_top: usize,
        tls_tp: usize,
        arg_a0: usize,
        flags_and_isa: usize,
    ) -> (Error, usize) {
        let (err, tref): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::THREAD_OP_SPAWN as usize => err,
                inlateout("a1") entry_va => tref,
                in("a2") stack_top,
                in("a3") tls_tp,
                in("a4") arg_a0,
                in("a5") flags_and_isa,
                in("a7") shared::SYSCALL_THREAD,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), tref)
    }

    /// ADR-T10：退出当前线程（`SYSCALL_THREAD = 27`, `THREAD_OP_EXIT`）；若为进程最后一个存活线程则等价于进程退出。
    #[inline]
    pub fn thread_exit(code: u32) -> ! {
        unsafe {
            asm!(
                "ecall",
                in("a0") shared::THREAD_OP_EXIT as usize,
                in("a1") code as usize,
                in("a7") shared::SYSCALL_THREAD,
                options(noreturn)
            );
        }
    }

    /// ADR-T10：阻塞等待同进程子线程 `tref` 退出并回收其内核线程槽（`SYSCALL_THREAD = 27`, `THREAD_OP_JOIN`）。
    #[inline]
    pub fn thread_join(tref: usize) -> (Error, u32) {
        let (err, status): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::THREAD_OP_JOIN as usize => err,
                inlateout("a1") tref => status,
                in("a7") shared::SYSCALL_THREAD,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), status as u32)
    }

    /// ADR-T10：获取当前线程防 ABA 打包标识 `(pid << 24) | tref`（`SYSCALL_THREAD = 27`, `THREAD_OP_SELF`）。
    #[inline]
    pub fn thread_self_packed() -> usize {
        let (_err, packed): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::THREAD_OP_SELF as usize => _err,
                lateout("a1") packed,
                in("a7") shared::SYSCALL_THREAD,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        packed
    }

    /// ADR-T10：获取当前线程 24 位防 ABA `tref`（`((tid_gen as usize) << 8) | tid`）。
    #[inline]
    pub fn thread_self() -> usize {
        thread_self_packed() & 0x00FF_FFFF
    }

    /// ADR-T10：查询线程快照或设置线程 `IsaTag` / 注意力权重（`SYSCALL_THREAD = 27`, `THREAD_OP_CTL`）。
    #[inline]
    pub fn thread_ctl(tref_or_slot: usize, subop: usize, val: usize) -> (Error, usize) {
        let (err, out): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::THREAD_OP_CTL as usize => err,
                inlateout("a1") tref_or_slot => out,
                in("a2") subop,
                in("a3") val,
                in("a7") shared::SYSCALL_THREAD,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), out)
    }

    /// ADR-T10：非阻塞轮询本进程 IPC 队列（`SYSCALL_THREAD = 27`, `THREAD_OP_IPC_TRY_RECV`；队列为空立即返回 `Error::NoData`）。
    #[inline]
    pub fn ipc_try_recv(msg: *mut Message) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::THREAD_OP_IPC_TRY_RECV as usize => err,
                in("a1") msg,
                in("a7") shared::SYSCALL_THREAD,
                options(preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// ADR-T10：按物理页帧（GPA + 页内偏移）索引的快速同步等待（`SYSCALL_FUTEX = 28`, `FUTEX_OP_WAIT`）。
    /// - `*uaddr != expected` 时零阻塞立即返回 `(Error::Success, FUTEX_WAIT_MISMATCH)`；
    /// - 被 `futex_wake` 唤醒返回 `(Error::Success, FUTEX_WAIT_WOKEN)`；
    /// - 超时（`timeout_ticks > 0`）返回 `(Error::NoData, 0)`。
    #[inline]
    pub fn futex_wait(uaddr: *const u32, expected: u32, timeout_ticks: u64) -> (Error, usize) {
        let (err, detail): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::FUTEX_OP_WAIT as usize => err,
                inlateout("a1") uaddr as usize => detail,
                in("a2") expected as usize,
                in("a3") timeout_ticks as usize,
                in("a7") shared::SYSCALL_FUTEX,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), detail)
    }

    /// ADR-T10：唤醒阻塞在同一物理地址 `uaddr` 上的至多 `max_wake` 个线程（`SYSCALL_FUTEX = 28`, `FUTEX_OP_WAKE`）。
    #[inline]
    pub fn futex_wake(uaddr: *const u32, max_wake: usize) -> (Error, usize) {
        let (err, woken): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::FUTEX_OP_WAKE as usize => err,
                inlateout("a1") uaddr as usize => woken,
                in("a2") max_wake,
                in("a7") shared::SYSCALL_FUTEX,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), woken)
    }

    /// ADR-T10：唤醒 `src_uaddr` 上至多 `wake_n` 个线程并将剩余至多 `move_n` 个等待者原子转移至 `dst_uaddr`（避免条件变量广播惊群）。
    #[inline]
    pub fn futex_requeue(
        src_uaddr: *const u32,
        dst_uaddr: *const u32,
        wake_n: usize,
        move_n: usize,
    ) -> (Error, usize) {
        let (err, woken): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") shared::FUTEX_OP_REQUEUE as usize => err,
                inlateout("a1") src_uaddr as usize => woken,
                in("a2") dst_uaddr as usize,
                in("a3") wake_n,
                in("a4") move_n,
                in("a7") shared::SYSCALL_FUTEX,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), woken)
    }

    #[inline]
    fn workspace_regs(op: usize, meta: usize, words: &mut [usize; 4]) -> (Error, usize) {
        let err: usize;
        let data: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") op => err,
                inlateout("a1") meta => data,
                inlateout("a2") words[0],
                inlateout("a3") words[1],
                inlateout("a4") words[2],
                inlateout("a5") words[3],
                in("a7") SYSCALL_WORKSPACE,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), data)
    }
}

/// 经 print syscall 的输出。仅 riscv64 目标编译（依赖 [`syscall`]）。
#[cfg(target_arch = "riscv64")]
pub mod console {
    use crate::syscall::putchar;

    pub fn putstr(s: &str) {
        for c in s.bytes() {
            putchar(c);
        }
    }

    pub fn decimal_bytes(mut n: usize, buf: &mut [u8; 20]) -> &[u8] {
        let mut i = buf.len();
        loop {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                return &buf[i..];
            }
        }
    }

    pub fn putdec(n: usize) {
        let mut buf = [0u8; 20];
        for b in decimal_bytes(n, &mut buf) {
            putchar(*b);
        }
    }

    pub fn puthex(v: usize) {
        putstr("0x");
        for shift in (0..usize::BITS).step_by(4).rev() {
            let nibble = ((v >> shift) & 0xf) as u8;
            putchar(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            });
        }
    }

    /// 2 位十六进制（0xNN；W1 证据行：8 位位图等小值——紧凑锚点，
    /// 与 puthex 的 16 位全宽区分；高位置零截断）。
    pub fn puthex8(v: usize) {
        putstr("0x");
        for shift in (0..8).step_by(4).rev() {
            let nibble = ((v >> shift) & 0xf) as u8;
            putchar(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            });
        }
    }

    /// 8 位十六进制（0xNNNNNNNN；W1 证据行：region HPA 类 32 位值——紧凑
    /// 锚点；高位超 32 位截断）。
    pub fn puthex32(v: usize) {
        putstr("0x");
        for shift in (0..32).step_by(4).rev() {
            let nibble = ((v >> shift) & 0xf) as u8;
            putchar(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            });
        }
    }

    /// 任意字节串的小写十六进制输出（E2b：32 字节 revision 地址的证据打印）。
    pub fn puthex_bytes(bytes: &[u8]) {
        for b in bytes {
            let hi = b >> 4;
            let lo = b & 0xf;
            putchar(if hi < 10 { b'0' + hi } else { b'a' + hi - 10 });
            putchar(if lo < 10 { b'0' + lo } else { b'a' + lo - 10 });
        }
    }

    /// 经 `SYSCALL_KLOG` 写入本 Workspace 的 `dmesg` 环形缓冲（仅系统服务有效，常规日志不污染交互终端）。
    pub fn klog(s: &str) {
        let _ = crate::syscall::klog(s.as_bytes());
    }

    pub fn klog_bytes(bytes: &[u8]) {
        let _ = crate::syscall::klog(bytes);
    }

    pub fn klog_dec(n: usize) {
        let mut buf = [0u8; 20];
        klog_bytes(decimal_bytes(n, &mut buf));
    }

    pub fn klog_hex(v: usize) {
        let mut buf = [0u8; 18];
        buf[0] = b'0';
        buf[1] = b'x';
        for (idx, shift) in (0..usize::BITS).step_by(4).rev().enumerate() {
            let nibble = ((v >> shift) & 0xf) as u8;
            buf[2 + idx] = if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            };
        }
        klog_bytes(&buf[..2 + (usize::BITS as usize / 4)]);
    }

    pub fn klog_hex8(v: usize) {
        let mut buf = [0u8; 4];
        buf[0] = b'0';
        buf[1] = b'x';
        for (idx, shift) in (0..8).step_by(4).rev().enumerate() {
            let nibble = ((v >> shift) & 0xf) as u8;
            buf[2 + idx] = if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            };
        }
        klog_bytes(&buf);
    }

    /// 安全审计/严重告警同时打印至 UART 并记录进 `dmesg` 环形缓冲。
    pub fn audit_str(s: &str) {
        putstr(s);
        klog(s);
    }

    pub fn audit_bytes(bytes: &[u8]) {
        for &b in bytes {
            putchar(b);
        }
        klog_bytes(bytes);
    }

    pub fn audit_dec(n: usize) {
        let mut buf = [0u8; 20];
        let digits = decimal_bytes(n, &mut buf);
        for &b in digits {
            putchar(b);
        }
        klog_bytes(digits);
    }

    pub fn audit_hex8(v: usize) {
        puthex8(v);
        klog_hex8(v);
    }
}

/// Legacy store/vfs 的固定容量 bootstrap allocator backend。
///
/// H2 使用 `mem` 的 page-local core：按 allocator 页对齐 arena、独立控制存储，
/// `layout.align() > 16` 或容量耗尽返回 null。这里只提供串行 bootstrap
/// 身份和固定 seed，不代表正式 Native Thread identity、熵或 D122 MM backing。
/// 正式 Package consumer 仍须通过原 MM reserve/commit/decommit/release 门。
pub mod bump {
    use core::alloc::{GlobalAlloc, Layout};
    use core::cell::UnsafeCell;
    use core::ptr::{self, NonNull};

    use mem::{Heap, Owner, Page, PAGE};

    /// 可用 payload arena 容量：原 1MiB + 128KiB，另有对齐余量和独立 metadata。
    pub const HEAP_SIZE: usize = 0x12_0000; // 1 MiB + 128 KiB
    /// `riscv64` 4 KiB PIE 服务（`store`/`vfs`）经 `service-mm` 按需映射的 2 MiB 堆区虚拟基址：
    /// `[0x5800_0000..0x5812_0000)` 承载 `mem::Heap`，`[0x5812_0000..0x5820_0000)` 留给服务侧暂存/DMA 跳板。
    pub const HEAP_ARENA_VA: usize = 0x5800_0000;

    // Derive the aligned window explicitly on host targets: some host linkers cap BSS alignment.
    #[cfg(not(target_arch = "riscv64"))]
    #[repr(align(16))]
    struct Arena([u8; HEAP_SIZE + PAGE - 1]);

    #[cfg(not(target_arch = "riscv64"))]
    struct ArenaCell(UnsafeCell<Arena>);
    #[cfg(not(target_arch = "riscv64"))]
    /// SAFETY：非 pub、单 hart 顺序执行（VU 进程无并发路径）。
    unsafe impl Sync for ArenaCell {}

    struct HeapCell(UnsafeCell<Option<Heap<'static>>>);
    /// SAFETY：同 ArenaCell。
    unsafe impl Sync for HeapCell {}

    // Independent bootstrap control storage; never allocated from payload [0..HEAP_SIZE).
    const HEAP_PAGES: usize = HEAP_SIZE / PAGE;
    const _: () = {
        assert!(
            HEAP_SIZE + core::mem::size_of::<[Page; HEAP_PAGES]>()
                <= crate::vfs_protocol::VFS_STORE_IO_OFF
        );
    };

    #[cfg(not(target_arch = "riscv64"))]
    struct ControlCell(UnsafeCell<[Page; HEAP_PAGES]>);
    #[cfg(not(target_arch = "riscv64"))]
    /// SAFETY: this legacy bootstrap backend has one serial owner.
    unsafe impl Sync for ControlCell {}
    #[cfg(not(target_arch = "riscv64"))]
    static CONTROL: ControlCell = ControlCell(UnsafeCell::new([const { Page::EMPTY }; HEAP_PAGES]));

    #[cfg(not(target_arch = "riscv64"))]
    static ARENA: ArenaCell = ArenaCell(UnsafeCell::new(Arena([0; HEAP_SIZE + PAGE - 1])));
    static HEAP: HeapCell = HeapCell(UnsafeCell::new(None));

    #[cfg(target_arch = "riscv64")]
    static mut ARENA_BLOCK_GPA: usize = 0;

    /// 在 `riscv64` 目标机向 `service-mm` 申请并映射 `HEAP_ARENA_VA`（2 MiB RW 块），消除静态大 `.bss`。
    #[cfg(target_arch = "riscv64")]
    pub fn ensure_arena_block() -> usize {
        unsafe {
            if ARENA_BLOCK_GPA != 0 {
                return ARENA_BLOCK_GPA;
            }
            let mut req = shared::Message::new();
            req.payload[0] = crate::mm_protocol::CMD_ALLOC;
            req.payload[8..16].copy_from_slice(&(HEAP_ARENA_VA as u64).to_le_bytes());
            req.payload[16..20].copy_from_slice(&(crate::mm_protocol::PERM_RW as u32).to_le_bytes());
            if crate::syscall::ipc_send(crate::pm_protocol::MM_PID, &req) != shared::Error::Success {
                return 0;
            }
            let mut rep = shared::Message::new();
            loop {
                if crate::syscall::ipc_recv(&mut rep) != shared::Error::Success {
                    return 0;
                }
                if rep.sender == crate::pm_protocol::MM_PID as u32
                    && rep.payload[0] == crate::mm_protocol::CMD_ALLOC
                {
                    let err = u32::from_le_bytes([
                        rep.payload[4],
                        rep.payload[5],
                        rep.payload[6],
                        rep.payload[7],
                    ]);
                    if err != 0 {
                        return 0;
                    }
                    let gpa = u64::from_le_bytes([
                        rep.payload[16],
                        rep.payload[17],
                        rep.payload[18],
                        rep.payload[19],
                        rep.payload[20],
                        rep.payload[21],
                        rep.payload[22],
                        rep.payload[23],
                    ]) as usize;
                    ARENA_BLOCK_GPA = gpa;
                    return gpa;
                }
            }
        }
    }

    #[cfg(target_arch = "riscv64")]
    #[inline]
    pub fn arena_block_gpa() -> usize {
        unsafe { ARENA_BLOCK_GPA }
    }

    fn heap() -> Option<&'static mut Heap<'static>> {
        // SAFETY：单 hart；本函数是 alloc/dealloc 的唯一入口。
        unsafe {
            let slot = &mut *HEAP.0.get();
            if slot.is_none() {
                #[cfg(target_arch = "riscv64")]
                let (base, control) = {
                    if ensure_arena_block() == 0 {
                        return None;
                    }
                    let ctrl = (HEAP_ARENA_VA + HEAP_SIZE) as *mut [Page; HEAP_PAGES];
                    (HEAP_ARENA_VA as *mut u8, &mut *ctrl)
                };
                #[cfg(not(target_arch = "riscv64"))]
                let (base, control) = {
                    let storage = (*ARENA.0.get()).0.as_mut_ptr();
                    let padding = (PAGE - storage as usize % PAGE) % PAGE;
                    (storage.add(padding), &mut *CONTROL.0.get())
                };
                // Local bootstrap identities, not kernel Thread/capability facts.
                *slot = Heap::new(
                    base,
                    HEAP_SIZE,
                    control,
                    Owner {
                        thread: 1,
                        epoch: 1,
                    },
                    1,
                )
                .ok();
            }
            slot.as_mut()
        }
    }

    /// 堆分配器实例（bin 内以 `#[global_allocator]` 声明）。
    /// 类型名保留 `BumpAllocator`：两处声明面零改动。
    pub struct BumpAllocator {
        _priv: (),
    }
    /// SAFETY：非 pub、单 hart 顺序执行。
    unsafe impl Sync for BumpAllocator {}

    impl BumpAllocator {
        pub const fn new() -> Self {
            BumpAllocator { _priv: () }
        }
    }

    unsafe impl GlobalAlloc for BumpAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if layout.size() == 0 {
                return layout.align() as *mut u8;
            }
            if layout.align() > 16 {
                return ptr::null_mut();
            }
            heap()
                .and_then(|h| h.alloc(layout.size()).ok())
                .map(|p| p.as_ptr())
                .unwrap_or(ptr::null_mut())
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            if layout.size() == 0 {
                return;
            }
            if let Some(p) = NonNull::new(ptr) {
                if let Some(heap) = heap() {
                    let _ = heap.dealloc(p);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn reset_for_test() {
        unsafe {
            *HEAP.0.get() = None;
            (*ARENA.0.get()).0.fill(0);
        }
    }
}

/// Task M2/M5/BIN-LORE：/bin 命令表一致性（tag/名字唯一；无槽 VA）。
#[cfg(test)]
mod bin_table_tests {
    use super::bin_protocol::{
        tag_from_name, BIN_APPS, IMAGE_CAP, TAG_CURL, TAG_CUT, TAG_DD, TAG_DF, TAG_DMESG, TAG_DNS,
        TAG_DU, TAG_EDIT, TAG_ENV, TAG_FASTFETCH, TAG_FREE, TAG_IFCONFIG, TAG_KILL, TAG_LORE,
        TAG_LSDEV, TAG_LZ4, TAG_MORE, TAG_MV, TAG_NETSTAT, TAG_PING, TAG_SHUTDOWN, TAG_SORT,
        TAG_STRESS, TAG_TOP, TAG_TR, TAG_UNAME, TAG_UNIQ, TAG_UPTIME, TAG_WC, TAG_WHICH,
    };
    use super::vfs_protocol::FS_CONTENT_MAX;

    #[test]
    fn bin_table_has_56_unique_entries() {
        assert_eq!(BIN_APPS.len(), 56);
        assert_eq!(BIN_APPS[14].name, "wc");
        assert_eq!(BIN_APPS[14].tag, TAG_WC);
        assert_eq!(BIN_APPS[23].name, "mv");
        assert_eq!(BIN_APPS[23].tag, TAG_MV);
        assert_eq!(BIN_APPS[24].name, "head");
        assert_eq!(BIN_APPS[25].name, "tail");
        assert_eq!(BIN_APPS[26].name, "grep");
        assert_eq!(BIN_APPS[27].name, "test");
        assert_eq!(BIN_APPS[28].name, "lore");
        assert_eq!(BIN_APPS[28].tag, TAG_LORE);
        assert_eq!(BIN_APPS[29].name, "netstat");
        assert_eq!(BIN_APPS[29].tag, TAG_NETSTAT);
        assert_eq!(BIN_APPS[30].name, "sort");
        assert_eq!(BIN_APPS[30].tag, TAG_SORT);
        assert_eq!(BIN_APPS[31].name, "uniq");
        assert_eq!(BIN_APPS[31].tag, TAG_UNIQ);
        assert_eq!(BIN_APPS[32].name, "dd");
        assert_eq!(BIN_APPS[32].tag, TAG_DD);
        assert_eq!(BIN_APPS[33].name, "tr");
        assert_eq!(BIN_APPS[33].tag, TAG_TR);
        assert_eq!(BIN_APPS[34].name, "cut");
        assert_eq!(BIN_APPS[34].tag, TAG_CUT);
        assert_eq!(BIN_APPS[35].name, "top");
        assert_eq!(BIN_APPS[35].tag, TAG_TOP);
        assert_eq!(BIN_APPS[36].name, "dmesg");
        assert_eq!(BIN_APPS[36].tag, TAG_DMESG);
        assert_eq!(BIN_APPS[37].name, "df");
        assert_eq!(BIN_APPS[37].tag, TAG_DF);
        assert_eq!(BIN_APPS[38].name, "which");
        assert_eq!(BIN_APPS[38].tag, TAG_WHICH);
        assert_eq!(BIN_APPS[39].name, "free");
        assert_eq!(BIN_APPS[39].tag, TAG_FREE);
        assert_eq!(BIN_APPS[40].name, "uptime");
        assert_eq!(BIN_APPS[40].tag, TAG_UPTIME);
        assert_eq!(BIN_APPS[41].name, "uname");
        assert_eq!(BIN_APPS[41].tag, TAG_UNAME);
        assert_eq!(BIN_APPS[42].name, "more");
        assert_eq!(BIN_APPS[42].tag, TAG_MORE);
        assert_eq!(BIN_APPS[43].name, "edit");
        assert_eq!(BIN_APPS[43].tag, TAG_EDIT);
        assert_eq!(BIN_APPS[44].name, "kill");
        assert_eq!(BIN_APPS[44].tag, TAG_KILL);
        assert_eq!(BIN_APPS[45].name, "env");
        assert_eq!(BIN_APPS[45].tag, TAG_ENV);
        assert_eq!(BIN_APPS[46].name, "ifconfig");
        assert_eq!(BIN_APPS[46].tag, TAG_IFCONFIG);
        assert_eq!(BIN_APPS[47].name, "ping");
        assert_eq!(BIN_APPS[47].tag, TAG_PING);
        assert_eq!(BIN_APPS[48].name, "dns");
        assert_eq!(BIN_APPS[48].tag, TAG_DNS);
        assert_eq!(BIN_APPS[49].name, "curl");
        assert_eq!(BIN_APPS[49].tag, TAG_CURL);
        assert_eq!(BIN_APPS[50].name, "shutdown");
        assert_eq!(BIN_APPS[50].tag, TAG_SHUTDOWN);
        assert_eq!(BIN_APPS[51].name, "lsdev");
        assert_eq!(BIN_APPS[51].tag, TAG_LSDEV);
        assert_eq!(BIN_APPS[52].name, "du");
        assert_eq!(BIN_APPS[52].tag, TAG_DU);
        assert_eq!(BIN_APPS[53].name, "lz4");
        assert_eq!(BIN_APPS[53].tag, TAG_LZ4);
        assert_eq!(BIN_APPS[54].name, "stress");
        assert_eq!(BIN_APPS[54].tag, TAG_STRESS);
        assert_eq!(BIN_APPS[55].name, "fastfetch");
        assert_eq!(BIN_APPS[55].tag, TAG_FASTFETCH);
        for (i, a) in BIN_APPS.iter().enumerate() {
            assert_eq!(
                a.tag,
                tag_from_name(a.name),
                "{}: tag ≠ tag_from_name",
                a.name
            );
            for (j, b) in BIN_APPS.iter().enumerate() {
                if i != j {
                    assert_ne!(a.tag, b.tag, "tag collision at {} vs {}", a.name, b.name);
                    assert_ne!(a.name, b.name, "name dup");
                }
            }
        }
    }

    #[test]
    fn bin_image_cap_decoupled_from_single_vfs_chunk() {
        assert_eq!(IMAGE_CAP, 256 * 1024);
        assert!(IMAGE_CAP > FS_CONTENT_MAX);
    }
}

#[cfg(test)]
mod vfs_read_tests {
    use super::vfs_protocol::{read_buffer_len, FS_CONTENT_MAX};

    #[test]
    fn whole_read_probes_one_byte_beyond_the_transfer_limit() {
        assert_eq!(read_buffer_len(0, 0), FS_CONTENT_MAX + 1);
    }

    #[test]
    fn ranged_reads_bound_the_transfer_independently_of_the_file_offset() {
        assert_eq!(read_buffer_len(0, 1), 1);
        assert_eq!(read_buffer_len(FS_CONTENT_MAX as u32 + 1, 7), 7);
        assert_eq!(read_buffer_len(1, 0), FS_CONTENT_MAX);
    }
}

#[cfg(test)]
mod vfs_statfs_wire_tests {
    use super::vfs_protocol::{VfsStatFsWire, STATFS_WIRE_LEN};

    #[test]
    fn statfs_wire_codec_roundtrips_all_fields() {
        let w = VfsStatFsWire::from_parts("lorefs", 512, 0x08, 127, 65536, 32000, 32000, 42, 0);
        let mut buf = [0u8; STATFS_WIRE_LEN];
        w.encode(&mut buf);
        let d = VfsStatFsWire::decode(&buf).unwrap();
        assert_eq!(d, w);
        assert_eq!(d.fs_type_str(), "lorefs");
    }
}

/// Task CLOCK-1：STAT `stat_mtime` host 单测。
#[cfg(test)]
mod vfs_stat_mtime_tests {
    use super::vfs_protocol::stat_mtime;

    #[test]
    fn short_payload_is_zero() {
        assert_eq!(stat_mtime(&[]), 0);
        assert_eq!(stat_mtime(&[0; 24]), 0);
    }

    #[test]
    fn reads_le_u64_at_24() {
        let mut p = [0u8; 32];
        p[24..32].copy_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(stat_mtime(&p), 0x0102_0304_0506_0708);
    }
}

// ---------------------------------------------------------------------------
// Task N2/N3（2026-08-16）：demo 编排协议常量（shell 内建 demo 命令与 pm
// 的协作面）。只追加新命令编号 11，1-10 语义不变。
//
// - CMD_NET_DEMO：demo net 需要 pm 执行 net 按需创建/退出（进程生命周期
//   owner = pm——filler 纪律/区块分配/watch/cap 快照全在 pm；FS-1 裁决
//   ①「NORMAL 不常驻 net」的按需触发路径）。shell 前台等待回复。
// - BANNER：NORMAL boot banner（shell 在 GO 后打印；**仅 NORMAL**——
//   VERIFY 的 shell 行为逐字不变）。
// ---------------------------------------------------------------------------
pub mod demo_protocol {
    /// pm 命令：net demo（shell → pm；payload[0]=CMD_NET_DEMO）。pm 执行
    /// 常驻受监督 `service-net` 模拟渠道一轮实测，回复
    /// [0]=11、[4..8]=err、[8..16]=rx_bytes u64 LE、[16..24]=
    /// throughput_bps u64 LE（CMD_METRICS 实测值——禁止硬编码）。
    pub const CMD_NET_DEMO: u8 = 11;
    /// NORMAL boot banner（一行；shell GO 后打印）。run.sh NORMAL 判定
    /// 锚点与本节互指。**纯 ASCII**（非 ASCII 字节会被 QEMU 控制台二次
    /// 编码，judgment 约定）。
    pub const BANNER: &str = "[sos-services] service-shell: ScriptOS v0.1-alpha - NORMAL mode (interactive; services quiet) - features: fs+snapshot / caps / blk / ws / net-on-demand; try 'help' / 'about' / 'feat' / 'demo <feat>'";
}

/// MEM-2/3：`BumpAllocator` 经 `mem::Heap` 回收。单测合成一条——
/// 堆是进程级 static，分测并行会互相 `reset`。
#[cfg(test)]
mod bump_recycle_tests {
    use super::bump::{reset_for_test, BumpAllocator, HEAP_SIZE};
    use core::alloc::{GlobalAlloc, Layout};

    #[test]
    fn size_class_recycles_aligns_and_is_one_mib() {
        assert_eq!(HEAP_SIZE, 0x12_0000);
        reset_for_test();
        let a = BumpAllocator::new();
        unsafe {
            let small = Layout::from_size_align(24, 1).unwrap();
            let p1 = a.alloc(small);
            assert!(!p1.is_null());
            assert_eq!(p1 as usize % 16, 0);
            a.dealloc(p1, small);
            let p2 = a.alloc(small);
            assert_eq!(p1, p2, "empty retained page must be reusable");
            a.dealloc(p2, small);

            let large = Layout::from_size_align(mem::PAGE + 1, 8).unwrap();
            let q1 = a.alloc(large);
            assert!(!q1.is_null());
            a.dealloc(q1, large);
            let q2 = a.alloc(large);
            assert_eq!(q1, q2, "released large range must be reusable");
            a.dealloc(q2, large);
        }
    }
}
