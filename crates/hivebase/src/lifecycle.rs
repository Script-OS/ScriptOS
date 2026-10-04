//! workspace 生命周期原语（Task B2：create/destroy/restart）。
//!
//! guest 表为固定容量数组（8 槽）：句柄 = 槽下标。页表池独立有 64 组，
//! 两者容量不一致。
//! B1 的静态 guest A/B 经 `create_fixture` 路径创建（区域固定 0x82000000/0x83000000、
//! 位于区域分配器范围之下，页表走池分配器 first-fit 恰好取到组 0/1 —— 与 B1
//! 页表地址一致，日志不回归）。
//!
//! 生命周期守卫：`destroy` 只拒绝状态为 Running 的 guest，Ready、Dead、Done
//! 均可通过该函数进入回收路径；这项状态检查本身不证明所有 hart 已完成停止。
//! workspace 销毁另用 `current_guest_ptr` 拒绝当前活动 guest。restart 重置上下文
//! 并重新载入镜像（真实重建）。
//!
//! 并发说明：B2 单 hart 顺序执行、无中断路由，guest 表访问都是同一执行流内的
//! 顺序访问，无数据竞争。可变全局用 `UnsafeCell` 包装类型承载（`static` 要求
//! `Sync`，而 `UnsafeCell` 本身 `!Sync`，故以非 pub 包装类型 + `unsafe impl Sync`
//! 恢复，SAFETY 论证见 `Guests` 定义处），所有访问经 `unsafe { &*X.0.get() }`，
//! SAFETY 依据 = 单 hart 顺序模型。
//! S0 R1：GUESTS 表 = (c) hart0 独占（R9：分配器/guest 表所有权不随形态转移）。

use core::cell::UnsafeCell;

use crate::alloc::{self, AllocError, REGION_ALLOC_BASE};
use crate::console::{putdec, puthex, putstr};
use crate::context::{
    GuestContext, GuestState, B_SERVICE_IMAGE_HPA_START, GUEST_OFFSET, KERNEL_GUEST_START,
    MMIO_SIZE, MMIO_START, RAMDISK_SIZE, RAMDISK_START, SERVICE_IMAGE_GPA_START,
    SERVICE_IMAGE_PAIR_SIZE, SHARED_CACHE_SIZE, SHARED_CACHE_START,
};
use crate::mmu::{
    build_bclone_map, build_bramdisk_map, build_identity_map, build_mmio_map, build_offset_map,
    build_ramdisk_map, build_shared_map, map_frame,
};

/// guest 表容量（句柄空间上限）。
pub const MAX_GUESTS: usize = 8;

#[derive(Clone, Copy)]
struct GuestSlot {
    in_use: bool,
    ctx: GuestContext,
}

/// 单 hart 固件全局：B2 无多线程、无中断路由（mideleg 未配置），
/// 所有访问都在同一顺序执行流中，不存在并发访问路径；
/// `UnsafeCell` 仅承载内部可变性（`UnsafeCell` 本身 `!Sync`，本包装
/// 以 SAFETY 论证恢复 `Sync` 以满足 `static` 的类型约束）。
/// R1 (c) hart0 独占。
struct Guests(UnsafeCell<[GuestSlot; MAX_GUESTS]>);
/// SAFETY：`Guests` 非 pub（仅本 crate 内使用）；本 crate 运行于单 hart
/// 顺序执行模型（无线程、无中断路由），所有访问点（unsafe 块）都在同一
/// 执行流内顺序发生，不存在跨执行流共享或数据竞争。
/// R1 (c) hart0 独占（S2 经决策 hart RPC）。
unsafe impl Sync for Guests {}

static GUESTS: Guests = Guests(UnsafeCell::new(
    [GuestSlot {
        in_use: false,
        ctx: GuestContext::new(),
    }; MAX_GUESTS],
));

/// 创建失败（结构化拒绝；诊断已在 create 内部打印）。
#[derive(Debug, PartialEq, Eq)]
pub enum CreateError {
    NoRegion,
    NoPageTable,
    GuestTableFull,
}

/// 生命周期操作失败（防御性：句柄越界/未在用）。
#[derive(Debug, PartialEq, Eq)]
pub struct BadHandle;

/// 创建 guest：从区域分配器取 2MiB 对齐区域 + 从页表池取一组页表，
/// 构建 G 阶段恒等映射并把镜像复制进区域。任一资源耗尽 → 打印诊断并返回
/// 结构化错误（已分配资源回滚），系统继续运行。
pub fn create(
    name: &'static str,
    size: usize,
    image_start: *const u8,
    image_end: *const u8,
) -> Result<usize, CreateError> {
    let (region_start, region_size) = match alloc::region_alloc(size) {
        Ok(ok) => ok,
        Err(AllocError::OutOfRegion) => {
            putstr("[hivebase] create guest '");
            putstr(name);
            putstr("': ");
            putdec(size >> 20);
            putstr(" MiB DENIED: region allocator exhausted (free ");
            putdec(alloc::region_free_total() >> 20);
            putstr(" MiB) — system continues\n");
            return Err(CreateError::NoRegion);
        }
        Err(AllocError::OutOfPageTables) => {
            return Err(CreateError::NoPageTable);
        }
    };
    let (root, mid) = match alloc::pt_alloc() {
        Ok(ok) => ok,
        Err(_) => {
            alloc::region_free(region_start, region_size);
            putstr("[hivebase] create guest '");
            putstr(name);
            putstr("' DENIED: page-table pool exhausted — system continues\n");
            return Err(CreateError::NoPageTable);
        }
    };
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::region_free(region_start, region_size);
            alloc::pt_free(root);
            putstr("[hivebase] create guest '");
            putstr(name);
            putstr("' DENIED: guest table full — system continues\n");
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        init_guest_slot(
            handle,
            name,
            region_start,
            region_size,
            root,
            mid,
            image_start,
            image_end,
        );
    }
    putstr("[hivebase] create guest '");
    putstr(name);
    putstr("' (");
    putdec(region_size >> 20);
    putstr(" MiB) -> handle ");
    putdec(handle);
    putstr(": region ");
    puthex(region_start);
    putstr("..");
    puthex(region_start + region_size);
    putstr(", hgatp root ");
    puthex(root);
    putstr("\n");
    Ok(handle)
}

/// C1 内核 guest 创建路径（D29）：区域固定（0x85000000..0x87000000，
/// 分配器 init 已预留 in-use 记录），页表走池分配器，**不做镜像 memcpy**——
/// 内核镜像由 QEMU `-device loader` 在装配期装入（链接=装载地址）。
/// F2（D44）扩展：hgatp 追加共享包 cache 区（0x89000000..0x8A000000）
/// 恒等 R|X 映射（追加到同一中间表，不零化——cache 与内核区同属 root 索引 2）。
/// J4（D50）扩展：hgatp 追加 RAM disk 块设备区（0x8A000000..0x8C000000）
/// 恒等 **RW** 映射（追加到同一中间表；无 X——数据面）。仅 A guest 映射本区。
/// MM/IPC 镜像使用 0x8F600000/0x8F800000 两个固定 GPA/HPA 槽，
/// 位于 kernel BSS 和动态 workspace 分配区之外。
/// Task H（D16/R7）扩展：hgatp 追加 virtio MMIO 设备区
/// （0x10000000..0x10200000）恒等 **RW** 映射（追加到独立 MMIO 中间表，root 索引 0；
/// 无 X——MMIO 寄存器面）。仅 A guest 映射本区（设备归 guest A 的网络渠道服务）。
pub fn create_kernel_fixture(
    name: &'static str,
    region_start: usize,
    region_size: usize,
) -> Result<usize, CreateError> {
    let (root, mid) = match alloc::pt_alloc() {
        Ok(ok) => ok,
        Err(_) => {
            putstr("[hivebase] create kernel guest '");
            putstr(name);
            putstr("' DENIED: page-table pool exhausted — system continues\n");
            return Err(CreateError::NoPageTable);
        }
    };
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::pt_free(root);
            putstr("[hivebase] create kernel guest '");
            putstr(name);
            putstr("' DENIED: guest table full — system continues\n");
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        build_identity_map(root, mid, region_start, region_size);
        // MM/IPC images live in two reserved frames beyond the kernel BSS.
        for offset in (0..SERVICE_IMAGE_PAIR_SIZE).step_by(crate::frames::FRAME) {
            map_frame(
                root,
                mid,
                SERVICE_IMAGE_GPA_START + offset,
                SERVICE_IMAGE_GPA_START + offset,
            );
        }
        // F2（D44）：共享包 cache 区恒等 R|X（只读，无写映射；追加不零化）
        build_shared_map(root, mid, SHARED_CACHE_START, SHARED_CACHE_SIZE);
        // J4（D50）：RAM disk 块设备区恒等 RW（无 X；追加不零化）
        build_ramdisk_map(root, mid, RAMDISK_START, RAMDISK_SIZE);
        // Task H（D16）：virtio MMIO 设备区恒等 RW（无 X；追加不零化，root[0]）
        build_mmio_map(root, mid, MMIO_START, MMIO_SIZE);
        // SAFETY：handle 由 alloc_slot 返回（在界内、已置 in_use）。
        let ctx = &mut (&mut *GUESTS.0.get())[handle].ctx;
        *ctx = GuestContext::new();
        ctx.handle = handle;
        ctx.name_ptr = name.as_ptr();
        ctx.name_len = name.len();
        ctx.sepc = region_start;
        ctx.vsatp = 0; // Bare：G 阶段负责翻译；VS 级页表由内核自建（D29）
        ctx.hgatp_root = root;
        ctx.region_start = region_start;
        ctx.region_size = region_size;
        // 无镜像：image_start/image_len 保持 null/0
    }
    putstr("[hivebase] create guest '");
    putstr(name);
    putstr("' (kernel fixture, ");
    putdec(region_size >> 20);
    putstr(" MiB) -> handle ");
    putdec(handle);
    putstr(": region ");
    puthex(region_start);
    putstr("..");
    puthex(region_start + region_size);
    putstr(", hgatp root ");
    puthex(root);
    putstr(", image loaded by QEMU -device loader (no memcpy), shared cache R|X, ramdisk ");
    puthex(RAMDISK_START);
    putstr("..");
    puthex(RAMDISK_START + RAMDISK_SIZE);
    putstr(" identity RW (D50), virtio MMIO ");
    puthex(MMIO_START);
    putstr("..");
    puthex(MMIO_START + MMIO_SIZE);
    putstr(" identity RW (D16)\n");
    Ok(handle)
}

/// F2（D44）第二 guest B2 创建路径：G 阶段**偏移映射** + 共享包 cache 区映射。
///
/// - 区域 = 0x87000000..0x89000000（分配器 init 已预留 in-use，配额语义）；
/// - hgatp 把 GPA `KERNEL_GUEST_START..+region_size` 偏移映射到 `region_start..`
///   （offset = GUEST_OFFSET = 0x02000000）——复用同一套 sos-kernel/服务二进制
///   （QEMU loader 把同一批镜像装到本区对应偏移），内核代码零改动；
/// - **W2（A1）**：共享包 cache 区映射改为 **B-clone 首块 + 余 7 块恒等**——
///   GPA 0x89000000..0x89200000 → B-clone（R|X；探针的 word0 校验指向
///   clone，内容一致——F2 判定等价迁移，见 PLAN Task W A1）+
///   0x89200000..0x8A000000 恒等 R|X（追加到同一中间表，不零化）；
/// - 探针镜像 memcpy 到 `probe_hpa`（B2 区域内），入口 GPA = probe_hpa - offset
///   （偏移映射生效——GPA 落在映射的 0x85000000..0x87000000 区间内）。
/// 页表走池分配器；不做其他镜像 memcpy（同 kernel fixture 的 loader 装配语义）。
/// **VERIFY 模式专用**（B2 = F2 探针，判定逐字回归）；NORMAL 的 B workspace
/// 走 [`create_workspace_b_fixture`]（真实内核 boot）。探针无 B-ramdisk 映射
/// （其越界读 GPA 0x8A000000 必须 G 阶段 fault → 仅 B2 终止——F2 隔离负向
/// 判定逐字）。
pub fn create_offset_fixture(
    name: &'static str,
    region_start: usize,
    region_size: usize,
    probe_hpa: usize,
    image_start: *const u8,
    image_end: *const u8,
) -> Result<usize, CreateError> {
    let (root, mid) = match alloc::pt_alloc() {
        Ok(ok) => ok,
        Err(_) => {
            putstr("[hivebase] create guest '");
            putstr(name);
            putstr("' DENIED: page-table pool exhausted — system continues\n");
            return Err(CreateError::NoPageTable);
        }
    };
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::pt_free(root);
            putstr("[hivebase] create guest '");
            putstr(name);
            putstr("' DENIED: guest table full — system continues\n");
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        // 偏移映射：GPA 0x85000000..0x87000000 → HPA 0x87000000..0x89000000
        build_offset_map(root, mid, KERNEL_GUEST_START, region_start, region_size);
        // W2（A1）：cache 首块 → B-clone（R|X）+ 余 7 块恒等 R|X（追加不零化）
        build_bclone_map(root, mid);
        build_shared_map(
            root,
            mid,
            SHARED_CACHE_START + crate::context::B_CLONE_SIZE,
            SHARED_CACHE_SIZE - crate::context::B_CLONE_SIZE,
        );
        let image_len = image_end as usize - image_start as usize;
        let dst = probe_hpa as *mut u8;
        for i in 0..image_len {
            *dst.add(i) = *image_start.add(i);
        }
        // SAFETY：handle 由 alloc_slot 返回（在界内、已置 in_use）。
        let ctx = &mut (&mut *GUESTS.0.get())[handle].ctx;
        *ctx = GuestContext::new();
        ctx.handle = handle;
        ctx.name_ptr = name.as_ptr();
        ctx.name_len = name.len();
        ctx.sepc = probe_hpa - GUEST_OFFSET; // 入口 GPA（偏移映射下执行）
        ctx.vsatp = 0; // Bare：G 阶段负责翻译
        ctx.hgatp_root = root;
        ctx.region_start = region_start;
        ctx.region_size = region_size;
        ctx.image_start = image_start;
        ctx.image_len = image_len;
    }
    putstr("[hivebase] create guest '");
    putstr(name);
    putstr("' (F2 offset fixture, ");
    putdec(region_size >> 20);
    putstr(" MiB) -> handle ");
    putdec(handle);
    putstr(": region ");
    puthex(region_start);
    putstr("..");
    puthex(region_start + region_size);
    putstr(", hgatp root ");
    puthex(root);
    putstr(" (GPA ");
    puthex(KERNEL_GUEST_START);
    putstr("..");
    puthex(KERNEL_GUEST_START + region_size);
    putstr(" offset-mapped, offset ");
    puthex(GUEST_OFFSET);
    putstr("), cache ");
    puthex(SHARED_CACHE_START);
    putstr("..");
    puthex(SHARED_CACHE_START + crate::context::B_CLONE_SIZE);
    putstr(" -> B-clone ");
    puthex(crate::context::B_CLONE_START);
    putstr(" (R|X), cache ");
    puthex(SHARED_CACHE_START + crate::context::B_CLONE_SIZE);
    putstr("..");
    puthex(SHARED_CACHE_START + SHARED_CACHE_SIZE);
    putstr(" identity R|X, probe @ HPA ");
    puthex(probe_hpa);
    putstr(" (entry GPA ");
    puthex(probe_hpa - GUEST_OFFSET);
    putstr(", image ");
    putdec(image_end as usize - image_start as usize);
    putstr(" bytes)\n");
    Ok(handle)
}

/// W2：B workspace 内核 guest 创建路径（NORMAL 的 ws 1 / VERIFY SRST 收口
/// 相位）——B 区第二完整 workspace 自驱启动的 guest 装配。
///
/// - 区域固定 = 0x87000000..0x89000000（分配器 init 预留 in-use，配额语义；
///   同 create_offset_fixture 的固定区域路径）；
/// - hgatp：偏移映射（GPA 0x85000000..0x87000000 → B 区）+ B-clone（cache
///   首块 → 0x8E000000，R|X——模式字节 'N' 落位）+ cache 余 7 块恒等 R|X
///   + **B-ramdisk**（GPA 0x8A000000..0x8C000000 → 0x8C000000，RW——B 的
///   vfs/blk 数据面隔离）+ MM/IPC 两个 GPA 0x8F600000/0x8F800000
///   分别映到 B 独立 HPA 0x8FA00000/0x8FC00000；
/// - 入口 = GPA 0x85000000（内核镜像 QEMU loader 平铺装入 B 区 0x87000000
///   起——objcopy 机制，见 run.sh）；**无 memcpy**（内核 + pm/mm/ip/store/
///   assembler 装配域镜像均由 loader 装入）。
/// - **virtio MMIO 恒等 RW**：物理挂载可见性在本层（G 阶段映射）。
///   未指定隐藏 → 默认可见（权限 tag 层未齐）。F2 探针不加。
///   设备由 HS 轮转串行；每笔 I/O 重装 QueuePFN。
pub fn create_workspace_b_fixture(name: &'static str) -> Result<usize, CreateError> {
    let region_start = crate::context::B_GUEST_START;
    let region_size = crate::context::B_GUEST_SIZE;
    let (root, mid) = match alloc::pt_alloc() {
        Ok(ok) => ok,
        Err(_) => {
            putstr("[hivebase] create B workspace guest '");
            putstr(name);
            putstr("' DENIED: page-table pool exhausted — system continues\n");
            return Err(CreateError::NoPageTable);
        }
    };
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::pt_free(root);
            putstr("[hivebase] create B workspace guest '");
            putstr(name);
            putstr("' DENIED: guest table full — system continues\n");
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        // 偏移映射：GPA 0x85000000..0x87000000 → HPA 0x87000000..0x89000000
        build_offset_map(root, mid, KERNEL_GUEST_START, region_start, region_size);
        // B sees the same service GPAs but owns different physical image frames.
        for offset in (0..SERVICE_IMAGE_PAIR_SIZE).step_by(crate::frames::FRAME) {
            map_frame(
                root,
                mid,
                SERVICE_IMAGE_GPA_START + offset,
                B_SERVICE_IMAGE_HPA_START + offset,
            );
        }
        // W2（A1）：cache 首块 → B-clone（R|X）+ 余 7 块恒等 R|X（追加不零化）
        build_bclone_map(root, mid);
        build_shared_map(
            root,
            mid,
            SHARED_CACHE_START + crate::context::B_CLONE_SIZE,
            SHARED_CACHE_SIZE - crate::context::B_CLONE_SIZE,
        );
        // W2（A2）：B-ramdisk（恒等 VA、偏移 HPA，RW 无 X；追加不零化）
        build_bramdisk_map(root, mid);
        // 与 A 同挂载：virtio MMIO 恒等 RW（/disk = fatfs）。
        build_mmio_map(root, mid, MMIO_START, MMIO_SIZE);
        // SAFETY：handle 由 alloc_slot 返回（在界内、已置 in_use）。
        let ctx = &mut (&mut *GUESTS.0.get())[handle].ctx;
        *ctx = GuestContext::new();
        ctx.handle = handle;
        ctx.name_ptr = name.as_ptr();
        ctx.name_len = name.len();
        ctx.sepc = KERNEL_GUEST_START; // 内核入口 GPA（偏移映射下执行）
        ctx.vsatp = 0; // Bare：G 阶段负责翻译；VS 级页表由内核自建（D29）
        ctx.hgatp_root = root;
        ctx.region_start = region_start;
        ctx.region_size = region_size;
        // 无镜像：内核/服务镜像由 QEMU loader 装配（image_start/len null/0）
    }
    if !crate::hs_note() {
        return Ok(handle);
    }
    putstr("[hivebase] create B workspace guest '");
    putstr(name);
    putstr("' (W2 kernel fixture, ");
    putdec(region_size >> 20);
    putstr(" MiB) -> handle ");
    putdec(handle);
    putstr(": region ");
    puthex(region_start);
    putstr("..");
    puthex(region_start + region_size);
    putstr(", hgatp root ");
    puthex(root);
    putstr(" (entry GPA ");
    puthex(KERNEL_GUEST_START);
    putstr(" offset-mapped, offset ");
    puthex(GUEST_OFFSET);
    putstr("), cache [0] -> B-clone ");
    puthex(crate::context::B_CLONE_START);
    putstr(" (R|X), cache [1..8] identity R|X, B-ramdisk ");
    puthex(crate::context::B_RAMDISK_START);
    putstr("..");
    puthex(crate::context::B_RAMDISK_START + crate::context::B_RAMDISK_SIZE);
    putstr(" (GPA ");
    puthex(RAMDISK_START);
    putstr("..");
    puthex(RAMDISK_START + RAMDISK_SIZE);
    putstr(" RW), virtio MMIO ");
    puthex(MMIO_START);
    putstr("..");
    puthex(MMIO_START + MMIO_SIZE);
    putstr(" identity RW — kernel image loaded by QEMU -device loader (no memcpy)\n");
    Ok(handle)
}

/// B1 fixture 创建路径：区域固定（静态 guest A/B，位于区域分配器范围之下），
/// 页表走池分配器。仅供 B1 回归场景使用。
pub fn create_fixture(
    name: &'static str,
    region_start: usize,
    region_size: usize,
    image_start: *const u8,
    image_end: *const u8,
) -> Result<usize, CreateError> {
    let (root, mid) = match alloc::pt_alloc() {
        Ok(ok) => ok,
        Err(_) => {
            putstr("[hivebase] create fixture '");
            putstr(name);
            putstr("' DENIED: page-table pool exhausted — system continues\n");
            return Err(CreateError::NoPageTable);
        }
    };
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::pt_free(root);
            putstr("[hivebase] create fixture '");
            putstr(name);
            putstr("' DENIED: guest table full — system continues\n");
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        init_guest_slot(
            handle,
            name,
            region_start,
            region_size,
            root,
            mid,
            image_start,
            image_end,
        );
    }
    putstr("[hivebase] create guest '");
    putstr(name);
    putstr("' (fixture, ");
    putdec(region_size >> 20);
    putstr(" MiB) -> handle ");
    putdec(handle);
    putstr(": region ");
    puthex(region_start);
    putstr("..");
    puthex(region_start + region_size);
    putstr(", hgatp root ");
    puthex(root);
    putstr("\n");
    Ok(handle)
}

/// 销毁 guest：真实回收区域（在分配器范围内的）与页表组，槽位释放可复用。
/// 仅拒绝状态为 Running 的 guest；Ready/Dead/Done 均可进入回收路径。
/// 此检查不构成 all-hart stop/drain 证明；workspace 另有当前活动 guest 守卫。
pub fn destroy(handle: usize) -> Result<(), BadHandle> {
    // SAFETY：单 hart 顺序执行（模块头注释）。
    unsafe {
        let slot = get_slot_mut(handle).ok_or(BadHandle)?;
        if matches!(slot.ctx.state, GuestState::Running { .. }) {
            // 防御性拒绝：仍在某 hart 上执行的 guest 不可销毁（Ready 可）。
            return Err(BadHandle);
        }
        let region_start = slot.ctx.region_start;
        let region_size = slot.ctx.region_size;
        let extra_n = slot.ctx.extra_n as usize;
        let extras = slot.ctx.extra_hpa;
        let root = slot.ctx.hgatp_root;
        let name = slot.ctx.name_str();
        // PT-3：先还散帧（独立 in-use 记录），再还恒等前缀。
        for i in 0..extra_n {
            let _ = alloc::region_free(extras[i], crate::frames::FRAME);
        }
        // fixture 静态区域（< 分配器起点）不属于分配器，跳过区域回收。
        let region_reclaimed =
            region_start >= REGION_ALLOC_BASE && alloc::region_free(region_start, region_size);
        let pt_reclaimed = alloc::pt_free(root);
        slot.in_use = false;
        putstr("[hivebase] destroy guest '");
        putstr(name);
        putstr("': region ");
        puthex(region_start);
        if region_reclaimed {
            putstr(" + page tables reclaimed (reusable)\n");
        } else {
            putstr(" (fixture, outside allocator range) + page tables reclaimed\n");
        }
        debug_assert!(pt_reclaimed);
        let _ = pt_reclaimed;
        Ok(())
    }
}

/// 重启 guest：重置上下文（寄存器/状态归 Ready）并重新载入镜像（真实重建）。
pub fn restart(handle: usize) -> Result<(), BadHandle> {
    // SAFETY：单 hart 顺序执行（模块头注释）。
    unsafe {
        let slot = get_slot_mut(handle).ok_or(BadHandle)?;
        let ctx = &mut slot.ctx;
        let name = ctx.name_str();
        let region_start = ctx.region_start;
        let region_size = ctx.region_size;
        let root = ctx.hgatp_root;
        let image_start = ctx.image_start;
        let image_len = ctx.image_len;
        *ctx = GuestContext::new();
        ctx.handle = handle;
        ctx.name_ptr = name.as_ptr();
        ctx.name_len = name.len();
        ctx.sepc = region_start;
        ctx.vsatp = 0; // Bare：VS 级不分页（B2 不变）
        ctx.region_start = region_start;
        ctx.region_size = region_size;
        ctx.prefix_size = region_size;
        ctx.hgatp_root = root;
        ctx.image_start = image_start;
        ctx.image_len = image_len;
        for i in 0..image_len {
            *((region_start as *mut u8).add(i)) = *image_start.add(i);
        }
        putstr("[hivebase] restart guest '");
        putstr(name);
        putstr("': context reset + image reloaded (");
        putdec(image_len);
        putstr(" bytes)\n");
        Ok(())
    }
}

/// 按句柄读 guest 上下文（Copy，供场景打印/汇总）。
pub fn ctx(handle: usize) -> Option<GuestContext> {
    get_slot(handle).map(|s| s.ctx)
}

/// 按句柄取可变上下文（供 run_guest 使用）。
///
/// SAFETY：调用方保证同一时刻只有一个 guest 在运行循环中借用；
/// 单 hart 顺序模型下天然成立。
pub unsafe fn ctx_mut(handle: usize) -> Option<&'static mut GuestContext> {
    get_slot_mut(handle).map(|s| &mut s.ctx)
}

fn alloc_slot() -> Option<usize> {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        for (i, s) in (&mut *GUESTS.0.get()).iter_mut().enumerate() {
            if !s.in_use {
                s.in_use = true;
                return Some(i);
            }
        }
    }
    None
}

fn get_slot(handle: usize) -> Option<&'static GuestSlot> {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        if handle < MAX_GUESTS && (&*GUESTS.0.get())[handle].in_use {
            Some(&(&*GUESTS.0.get())[handle])
        } else {
            None
        }
    }
}

unsafe fn get_slot_mut(handle: usize) -> Option<&'static mut GuestSlot> {
    // SAFETY：单 hart 顺序执行；调用方保证无重叠借用。
    if handle < MAX_GUESTS && (&*GUESTS.0.get())[handle].in_use {
        Some(&mut (&mut *GUESTS.0.get())[handle])
    } else {
        None
    }
}

/// 初始化一个 guest 槽：构建 G 阶段恒等映射 + 清空整个 backing + 复制镜像 + 初始上下文。
unsafe fn init_guest_slot(
    handle: usize,
    name: &'static str,
    region_start: usize,
    region_size: usize,
    root: usize,
    mid: usize,
    image_start: *const u8,
    image_end: *const u8,
) {
    build_identity_map(root, mid, region_start, region_size);
    let image_len = image_end as usize - image_start as usize;
    let dst = region_start as *mut u8;
    // region_size 是分配器实际交付的长度；先清完整新 owner 范围，再覆盖镜像。
    // loader-owned kernel/B 区及局部 offset probe 不走这个 identity 入口。
    core::ptr::write_bytes(dst, 0, region_size);
    for i in 0..image_len {
        *dst.add(i) = *image_start.add(i);
    }
    // SAFETY：handle 由 alloc_slot 返回（在界内、已置 in_use）。
    let ctx = &mut (&mut *GUESTS.0.get())[handle].ctx;
    *ctx = GuestContext::new();
    ctx.handle = handle;
    ctx.name_ptr = name.as_ptr();
    ctx.name_len = name.len();
    ctx.sepc = region_start;
    ctx.vsatp = 0; // Bare：VS 级不分页（B2 不变）
    ctx.hgatp_root = root;
    ctx.region_start = region_start;
    ctx.region_size = region_size;
    ctx.prefix_size = region_size;
    ctx.image_start = image_start;
    ctx.image_len = image_len;
}
