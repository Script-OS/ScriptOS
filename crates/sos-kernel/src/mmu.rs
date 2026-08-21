//! 内核自建 VS 级 Sv39 页表（D29）：内核区恒等 U=0 共享、进程区 U=1 独立（E5）。
//!
//! D1 演进（E5 落地，D33）：每进程独立 Sv39 根页表 ——
//! - **内核区共享**：所有根（含内核自身根与各进程根）的 root[2] 都指向同一个
//!   `KERNEL_MID_KERNEL`（0x85000000..0x87000000 恒等、U=0）；内核在 trap 内
//!   总是以「当前进程的根」运行（entry.S 从独立 AddressSpace projection 恢复
//!   satp），因此内核代码
//!   在任何进程上下文都可寻址。
//! - **用户区独立**：进程 i 的 root[1] 指向 `PROC_MIDS_USER[i]`（U=1 leaf），
//!   只含该进程自己的映射；P1/P2 从 Task C 的共享根迁移为各持独立根
//!   （VA 保持 0x40000000/0x40200000 不回归），服务与 P3 统一链接 VA 0x40000000
//!   （独立地址空间 → 全区同 VA 合法）。
//!
//! 2MiB 区块粒度（D33）：map/unmap 只操作用户中间表的 2MiB leaf；
//! 区块的分配策略在 Memory Manager 服务（D2），内核只提供 **GVA↔GPA**
//! 映射原语（PT-5）。HPA 不进内核；恒等窗口下 GPA 数值 = 旧 HPA 常量。
//!
//! 注意：这是 VS 级页表 —— U 位语义正常（U=0 内核、U=1 用户），
//! 与 G 阶段叶 PTE 必须 U=1 的 QEMU 行为（B1 平台事实①）无关。

use core::cell::UnsafeCell;

use crate::console::{putdec, puthex, putstr};
use crate::proc;
use shared::Error;

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;

/// 内核 leaf（U=0）：V|R|W|X|A|D。
const PTE_KERNEL_LEAF: usize = PTE_V | PTE_R | PTE_W | PTE_X | PTE_A | PTE_D;
/// 用户 leaf 公共位（U=1）：V|U|A|D；R/W/X 由 perm 参数决定。
const PTE_USER_COMMON: usize = PTE_V | PTE_U | PTE_A | PTE_D;
/// cache 区 leaf（D46，Task I）：V|R|U|A|D——只读、用户可读（无 W/X）。
/// 与 hivebase G 阶段 R|X 的组合：VS 段收紧为 R（无 X），VU 只能读不能执行。
const PTE_CACHE_LEAF: usize = PTE_V | PTE_R | PTE_U | PTE_A | PTE_D;
/// RAM disk 块设备区 leaf（D50，Task J4）：V|R|W|U|A|D——用户可读**可写**、
/// 不可执行（无 X）。块设备服务（VU）直读直写数据面：经内核共享中间表
/// 映射进**全部** VU 进程根（与 cache 区同款共享段），服务以 VA
/// 0x8A000000 + 块号×512 直接搬运；hivebase G 阶段对 A guest 本区 RW
/// （B2 无本区 G 阶段映射——数据面归 guest A 的块设备服务，D50）。
const PTE_RAMDISK_LEAF: usize = PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D;

/// virtio MMIO 设备区 leaf（Task H，D16）：V|R|W|U|A|D——用户可读**可写**、
/// 不可执行（无 X）。网络渠道服务（VU）直访设备寄存器：经内核**共享中间表**
/// 映射进全部 VU 进程根（root[0] → KERNEL_MID_MMIO，与 ramdisk 同款共享段）。
/// hivebase G 阶段对 A guest 本区 RW（Task H 追加）。per-process 设备映射
/// 为 Deferred Concern（ceiling = 全可信进程；trigger = 不可信进程引入；
/// upgrade = 4KiB 叶级映射 + 设备授权表）。
const PTE_MMIO_LEAF: usize = PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D;

/// 内核区（D29：0x85000000..0x87000000，恒等）。
pub const KERNEL_VBASE: usize = 0x8500_0000;
pub const KERNEL_VSIZE: usize = 0x0200_0000; // 32MiB
/// 2MiB 区块大小。
pub const MEGAPAGE: usize = 2 * 1024 * 1024;
/// 用户区下界（vpn[2]=1：0x40000000..0x80000000 段）。
pub const USER_VBASE: usize = 0x4000_0000;
/// 用户区上界（含）。
pub const USER_VEND: usize = 0x8000_0000;

/// 共享包 cache 区（D46/F2：0x89000000..0x8A000000，16MiB，QEMU loader 装配期
/// 装入执行器映像与 wasm 模块；hivebase G 阶段 R|X 只读、配额豁免）。
/// 内核根对 cache 区加 **U=1 R** 只读映射（Task I 授权内核改动）——执行器
/// （VU）直读 cache VA 装载 wasm 模块 = D46「运行期从存储装载程序」的 VS 级
/// 数据路径；全部 VU 进程共享只读访问（与 F2 跨 guest 只读共享语义一致）。
pub const CACHE_VBASE: usize = 0x8900_0000;
/// cache 区大小（16MiB）。
pub const CACHE_VSIZE: usize = 0x0100_0000;

/// RAM disk 块设备区（D50/Task J4：0x8A000000..0x8C000000，32MiB，512B 块
/// ×65536——FS 无关块设备数据面；与 hivebase RAMDISK_START/SIZE 互指）。
/// 内核共享中间表（root[2]）加 **U=1 RW** 映射（无 X）——块设备服务
/// （service-blk，well-known pid 11）VU 直读直写；全部 VU 进程共享本段
/// （与 cache 区同款共享中间表，D46/D50）。
pub const RAMDISK_VBASE: usize = 0x8A00_0000;
/// RAM disk 区大小（32MiB = 65536 块 × 512B）。
pub const RAMDISK_VSIZE: usize = 0x0200_0000;

/// virtio MMIO 设备区（Task H/D16：0x10000000..0x102000000，2MiB，恒等 RW）。
/// QEMU virt 机 virtio-mmio 基址 0x10001000 落在本区（首槽；net 服务实现时
/// 读 magic 0x74726976 实证）。与 hivebase MMIO_START/SIZE 互指。root 索引 0
/// （0x10000000 >> 30 == 0）——内核共享中间表 KERNEL_MID_MMIO 挂在全部根的
/// root[0]（内核区/cache/ramdisk 在 root[2]）。VU 直访 VA 0x10000000 段。
pub const MMIO_VBASE: usize = 0x1000_0000;
/// MMIO 区大小（2MiB = 1 个 2MiB 叶）。
pub const MMIO_VSIZE: usize = 0x0020_0000;

/// P1 用户虚拟区（2MiB）。
pub const P1_VBASE: usize = 0x4000_0000;
/// P2 用户虚拟区（2MiB）。
pub const P2_VBASE: usize = 0x4020_0000;
/// service-pm 用户虚拟区（D33：全区统一链接 VA）。
pub const PM_VBASE: usize = 0x4000_0000;
/// P3（client-test）用户虚拟区（由 PM 经 process_create 指定）。
/// 内核不直接引用（PM 经请求参数传入）；仅供 p1.S/run.sh/文档互指。
#[allow(dead_code)]
pub const P3_VBASE: usize = 0x4000_0000;

/// P1 进程 HPA（内核 guest 区域内；QEMU loader 装配的镜像同理）。
pub const P1_HPA: usize = 0x8680_0000;
/// P2 进程 HPA（内核 guest 区域内）。
pub const P2_HPA: usize = 0x86A0_0000;
/// service-pm 镜像 HPA（QEMU `-device loader` 装配期装入，D29 同机制）。
pub const PM_HPA: usize = 0x86C0_0000;
/// P3（client-test）镜像 HPA（QEMU loader 装入；PM 收到创建请求后映射）。
/// 常量供 run.sh/p1.S 互指使用；内核不直接引用（PM 经请求参数传入）。
#[allow(dead_code)]
pub const P3_HPA: usize = 0x86E0_0000;
/// service-mm 镜像 HPA（D2：QEMU loader 装入，well-known pid 2）。
pub const MM_HPA: usize = 0x8520_0000;
/// service-mm 用户虚拟区（统一链接 VA，D33）。
pub const MM_VBASE: usize = 0x4000_0000;
/// service-ipc-reg 镜像 HPA（D2：QEMU loader 装入，well-known pid 3）。
pub const IP_HPA: usize = 0x8540_0000;
/// service-ipc-reg 用户虚拟区（统一链接 VA，D33）。
pub const IP_VBASE: usize = 0x4000_0000;
/// service-assembler 镜像 HPA（F1 D36/D44：QEMU loader 装入 0x86600000，
/// well-known pid 8；由 service-pm 在 D1 done 预创建——彼时 slot 0–7 全
/// 占用，确定性落入 slot 8；sos-services/service_pm.rs 经 store_protocol::
/// ASM_HPA 创建，本常量供断言/run.sh 互指）。
#[allow(dead_code)]
pub const ASM_HPA: usize = 0x8660_0000;
/// service-assembler 用户虚拟区（统一链接 VA，D33）。
#[allow(dead_code)]
pub const ASM_VBASE: usize = 0x4000_0000;
/// MM 服务区块池范围（D34：固定 6 块 @ 0x85600000..0x86200000；分配策略
/// 在服务层，内核只校验 map_block 的 **GPA** 几何与边界）。常量供
/// service-mm/p1.S 互指（内核不直接引用池内容）。PT-5：这些是 GPA。
#[allow(dead_code)]
pub const MM_POOL_START: usize = 0x8560_0000;
/// 区块池结束（含）。
#[allow(dead_code)]
pub const MM_POOL_END: usize = 0x8620_0000;
/// F1 池扩展块 7（D44 区块池 6→8 + 架构师裁决 2026-08-14「死亡镜像复用」）：
/// client-store 镜像块 0x86400000——CS 于 E2b 末经 pm 退出协议死亡，其镜像
/// 块归还池。时序纪律（权威注释见 service-mm BLOCK_POOL）：峰值并发
/// 8 块（F1b/G 场景；G = P1 块0 + store 3 + asm 1 + 3 块场景区块）；
/// 下标 6/7 仅在 CS/P3 镜像进程死亡后可达，死亡镜像复用前提不变。
/// 本常量供编译期断言（内核不直接引用池内容）。
#[allow(dead_code)]
pub const MM_POOL_REUSE_CS: usize = 0x8640_0000;
/// F1 池扩展块 8：P3（client-test）镜像块 0x86E00000——P3 于 D2 前经 pm
/// 退出协议死亡，其镜像块归还池（纪律同 MM_POOL_REUSE_CS）。
#[allow(dead_code)]
pub const MM_POOL_REUSE_P3: usize = 0x86E0_0000;

/// S1（docs/roadmap/milestones/closed-world-cutover.md §15.1）new-ABI 自测程序（abi_probe.S）镜像 HPA：复用 P1
/// 镜像区 0x86800000（内核 guest 区 G 阶段 RW；'A' 模式不创建 P1，块
/// 空闲）。仅 'A' 模式 boot 装载，旧模式不触碰本块。
pub const ABI_PROBE_HPA: usize = 0x8680_0000;
/// S1 new-ABI 自测程序用户虚拟区（旧 create_process 同款 2MiB 块几何）。
pub const ABI_PROBE_VBASE: usize = 0x4000_0000;

/// 镜像可映射的最低 GPA：内核镜像+栈占用首个 2MiB 区块（0x85000000 起），
/// 该区块不得以 U=1 暴露给进程（否则用户可读写内核镜像）。
pub const IMG_HPA_MIN: usize = KERNEL_VBASE + MEGAPAGE;

/// 中间表项数。
const MID_ENTRIES: usize = 512;

// D1/D2 静态布局不变量（编译期校验：几何自洽 + 镜像区/区块池互不重叠）。
// P3 常量在此被引用（p1.S/run.sh 亦按此硬编码互指）。
// F1（D44）：新增 ASM 镜像 0x86600000 与池扩展块（死亡镜像复用）断言——
// 静态断言只能锁几何（对齐/区域内/不与常活镜像重叠）；「池块 7/8 在可达
// 分配时刻前其镜像进程已死亡」是时序事实——峰值并发 8 块（F1b/G 场景），
// 下标 6/7 仅在 CS/P3 镜像进程死亡后可达，死亡镜像复用前提不变；
// 权威时序纪律见 sos-services/service_mm.rs BLOCK_POOL 注释。
const _: () = {
    assert!(P1_HPA % MEGAPAGE == 0 && P2_HPA % MEGAPAGE == 0);
    assert!(PM_HPA % MEGAPAGE == 0 && P3_HPA % MEGAPAGE == 0);
    assert!(MM_HPA % MEGAPAGE == 0 && IP_HPA % MEGAPAGE == 0);
    assert!(ASM_HPA % MEGAPAGE == 0);
    assert!(P1_HPA >= IMG_HPA_MIN && P1_HPA + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE);
    assert!(P2_HPA >= IMG_HPA_MIN && P2_HPA + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE);
    assert!(PM_HPA >= IMG_HPA_MIN && PM_HPA + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE);
    assert!(P3_HPA >= IMG_HPA_MIN && P3_HPA + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE);
    assert!(MM_HPA >= IMG_HPA_MIN && MM_HPA + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE);
    assert!(IP_HPA >= IMG_HPA_MIN && IP_HPA + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE);
    assert!(ASM_HPA >= IMG_HPA_MIN && ASM_HPA + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE);
    assert!(MM_POOL_START % MEGAPAGE == 0 && MM_POOL_END % MEGAPAGE == 0);
    assert!(MM_POOL_START >= IMG_HPA_MIN && MM_POOL_END <= KERNEL_VBASE + KERNEL_VSIZE);
    // 区块池首 6 块（0x85600000..0x86200000）与全部镜像区无重叠
    assert!(MM_POOL_END <= P1_HPA);
    assert!(IP_HPA + MEGAPAGE <= MM_POOL_START);
    // F1 池扩展块几何：CS 镜像块与 P3 镜像块（死亡镜像复用，裁决 2026-08-14）
    assert!(
        MM_POOL_REUSE_CS % MEGAPAGE == 0
            && MM_POOL_REUSE_CS >= IMG_HPA_MIN
            && MM_POOL_REUSE_CS + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE
    );
    assert!(
        MM_POOL_REUSE_P3 % MEGAPAGE == 0
            && MM_POOL_REUSE_P3 >= IMG_HPA_MIN
            && MM_POOL_REUSE_P3 + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE
    );
    // 池块 7 = client-store 镜像块（sos-services store_protocol::CLIENT_HPA）
    assert!(MM_POOL_REUSE_CS == 0x8640_0000);
    // 池块 8 = P3 镜像块
    assert!(MM_POOL_REUSE_P3 == P3_HPA);
    // 复用块位于首 6 块区间之上、常活镜像之下；ASM 镜像夹在两复用块之间
    assert!(MM_POOL_REUSE_CS >= MM_POOL_END && MM_POOL_REUSE_CS != MM_POOL_END);
    assert!(MM_POOL_REUSE_CS + MEGAPAGE == ASM_HPA);
    assert!(ASM_HPA + MEGAPAGE == P1_HPA);
    assert!(
        MM_POOL_REUSE_P3 > ASM_HPA && MM_POOL_REUSE_P3 + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE
    );
    // 复用块不与常活镜像（ASM/P1/P2/PM/MM/IP）重叠
    assert!(MM_POOL_REUSE_CS != ASM_HPA && MM_POOL_REUSE_P3 != ASM_HPA);
    assert!(MM_POOL_REUSE_CS != P1_HPA && MM_POOL_REUSE_CS != P2_HPA && MM_POOL_REUSE_CS != PM_HPA);
    assert!(MM_POOL_REUSE_CS != MM_HPA && MM_POOL_REUSE_CS != IP_HPA);
    assert!(MM_POOL_REUSE_P3 != P1_HPA && MM_POOL_REUSE_P3 != P2_HPA && MM_POOL_REUSE_P3 != PM_HPA);
    // 全部镜像区两两互异
    assert!(P1_HPA != P2_HPA && P1_HPA != PM_HPA && P1_HPA != P3_HPA);
    assert!(P2_HPA != PM_HPA && P2_HPA != P3_HPA && PM_HPA != P3_HPA);
    assert!(MM_HPA != IP_HPA && MM_HPA != P1_HPA && IP_HPA != P2_HPA);
    assert!(
        ASM_HPA != MM_HPA
            && ASM_HPA != IP_HPA
            && ASM_HPA != P1_HPA
            && ASM_HPA != P2_HPA
            && ASM_HPA != PM_HPA
            && ASM_HPA != P3_HPA
    );
    assert!(P1_VBASE % MEGAPAGE == 0 && P1_VBASE >= USER_VBASE && P1_VBASE < USER_VEND);
    assert!(P2_VBASE % MEGAPAGE == 0 && P2_VBASE >= USER_VBASE && P2_VBASE < USER_VEND);
    assert!(PM_VBASE % MEGAPAGE == 0 && PM_VBASE >= USER_VBASE && PM_VBASE < USER_VEND);
    assert!(P3_VBASE % MEGAPAGE == 0 && P3_VBASE >= USER_VBASE && P3_VBASE < USER_VEND);
    assert!(MM_VBASE % MEGAPAGE == 0 && MM_VBASE >= USER_VBASE && MM_VBASE < USER_VEND);
    assert!(IP_VBASE % MEGAPAGE == 0 && IP_VBASE >= USER_VBASE && IP_VBASE < USER_VEND);
    assert!(ASM_VBASE % MEGAPAGE == 0 && ASM_VBASE >= USER_VBASE && ASM_VBASE < USER_VEND);
    // D46（Task I）：cache 区几何——2MiB 对齐、紧邻 B 区之后、与内核区无重叠、
    // 8 个 2MiB leaf 落在共享中间表 vpn[2]=2 段内（0x89000000>>30 == 2）。
    assert!(CACHE_VBASE % MEGAPAGE == 0 && CACHE_VSIZE % MEGAPAGE == 0);
    assert!(CACHE_VBASE >= KERNEL_VBASE + KERNEL_VSIZE);
    assert!(CACHE_VBASE + CACHE_VSIZE == 0x8A00_0000);
    assert!(CACHE_VBASE >> 30 == KERNEL_VBASE >> 30);
    assert!(CACHE_VSIZE / MEGAPAGE == 8);
    // D50（Task J4）：RAM disk 区几何——2MiB 对齐、紧邻 cache 区、16 个
    // 2MiB leaf 落在同一共享中间表 vpn[2]=2 段内（0x8A000000>>30 == 2）、
    // 与 hivebase RAMDISK_START/SIZE 互指一致。
    assert!(RAMDISK_VBASE % MEGAPAGE == 0 && RAMDISK_VSIZE % MEGAPAGE == 0);
    assert!(RAMDISK_VBASE == CACHE_VBASE + CACHE_VSIZE);
    assert!(RAMDISK_VBASE + RAMDISK_VSIZE == 0x8C00_0000);
    assert!(RAMDISK_VBASE >> 30 == KERNEL_VBASE >> 30);
    assert!(RAMDISK_VSIZE / MEGAPAGE == 16);
    // Task H（D16）：MMIO 区几何——2MiB 对齐、单叶（2MiB）、root 索引 0
    // （与内核区 root 索引 2 不同根项）、与全部既有区不重叠、覆盖 QEMU
    // virtio-mmio 基址 0x10001000、与 hivebase MMIO_START/SIZE 互指一致。
    assert!(MMIO_VBASE % MEGAPAGE == 0 && MMIO_VSIZE % MEGAPAGE == 0);
    assert!(MMIO_VSIZE / MEGAPAGE == 1);
    assert!(MMIO_VBASE >> 30 == 0 && MMIO_VBASE >> 30 != KERNEL_VBASE >> 30);
    assert!(MMIO_VBASE + MMIO_VSIZE <= USER_VBASE); // 低于用户区
    assert!(MMIO_VBASE <= 0x1000_1000 && 0x1000_1000 + 0x200 <= MMIO_VBASE + MMIO_VSIZE);
};

// ---------------------------------------------------------------------------
// Task K（2026-08-15）+ 三模式 debug 分级（2026-08-17）：启动模式字节——
// shared-cache.bin offset 0x20（HPA = VA = 0x89000020，cache 区 G 阶段恒等
// R|X）。三元化：
// - 'V' = VERIFY（默认，全部测试场景与证据行逐字回归）；
// - 'D' = 应用级 debug（interactive-debug：K 噪音 gate 保持 + clean gate
//   关闭——命令执行证据行（exec 链/退出与死亡转换行）照常打印，承载
//   interactive-debug 全判定集）；
// - 'N' = 纯净 NORMAL（interactive：K 噪音 gate 保持 + clean gate 打开——
//   仅用户可见输出；内核只留 boot 行、SRST 行、PANIC/fatal、死亡记录
//   投递行）。
// boot 时读一次（satp 启用前的 Bare 直写阶段）；读取失败/值非 V/D/N/A 一律
// 按 VERIFY 处理（防御性默认——测试判定不因未知字节消失）。本模块持有
// 静态：读点 = init() 首行（main.rs 调用序列 copy_image → mmu::init →
// proc::init → process_create ×5，全部 gated 日志点都在其后）。
// ---------------------------------------------------------------------------

/// 模式字节地址（cache 区 +0x20；run.sh 生成 shared-cache.bin 时写入）。
const MODE_BYTE_ADDR: usize = CACHE_VBASE + 0x20;
/// NORMAL 模式字节值。
const MODE_NORMAL: u8 = b'N';
/// DEBUG 模式字节值。
const MODE_DEBUG: u8 = b'D';
/// ABI 锚点模式字节值（S1，docs/roadmap/milestones/closed-world-cutover.md §15.1：'A' = 只装载 new-ABI 自测程序，
/// 不启动旧世界服务/演示进程；harness 外部 timeout + pkill 退出）。
const MODE_ABI: u8 = b'A';

/// 启动模式（0 = 未初始化，b'N' = NORMAL、b'D' = DEBUG，其余 = VERIFY）。
struct BootMode(UnsafeCell<u8>);
/// SAFETY：非 pub、单 hart 顺序执行（与其它启动期静态同款）。
unsafe impl Sync for BootMode {}

static BOOT_MODE: BootMode = BootMode(UnsafeCell::new(0));

/// NORMAL 面模式？（'D' | 'N'；false = VERIFY）。K 噪音日志 gate 的判定源
/// （语义不变：VERIFY 全日志，'D'/'N' 均静默噪音类）。
pub fn mode_normal() -> bool {
    // SAFETY：单 hart 顺序执行；init() 启动期写一次，此后只读。
    let m = unsafe { *BOOT_MODE.0.get() };
    m == MODE_NORMAL || m == MODE_DEBUG
}

/// 纯净 NORMAL 模式？（== 'N'）。clean gate 的判定源——仅 'N' 静默
/// 命令执行证据行（process_exit 成功行 / death watcher-none 行 /
/// IPC InvalidPid 行）；'D' 与 'V' 均打印。
pub fn mode_clean() -> bool {
    // SAFETY：单 hart 顺序执行；init() 启动期写一次，此后只读。
    unsafe { *BOOT_MODE.0.get() == MODE_NORMAL }
}

/// ABI 锚点模式？（== 'A'，S1）。'A' 下内核只创建 new-ABI 自测进程
/// （docs/roadmap/milestones/closed-world-cutover.md §15.1 S1：D112 双 dispatcher 窗口的 QEMU 锚点），旧世界
/// 场景证据行与调度噪音行不打印。
pub fn mode_abi() -> bool {
    // SAFETY：单 hart 顺序执行；init() 启动期写一次，此后只读。
    unsafe { *BOOT_MODE.0.get() == MODE_ABI }
}

/// Bare 直写阶段读原始模式字节（main.rs 的 'A' 早期分支判定；与 init()
/// 首行同源同值）。satp 启用后内核（SUM=0）不可再读 cache 区 U=1 页，
/// 因此早期分支必须经本入口完成。
pub fn boot_mode_byte() -> u8 {
    // SAFETY：单 hart 顺序执行；G 阶段 cache 区恒等 R|X，启动期可读。
    unsafe { core::ptr::read_volatile(MODE_BYTE_ADDR as *const u8) }
}

/// 内核自身根表（启动期至首个 _enter_user 前使用；此后内核随进程根运行）。
#[repr(align(4096))]
struct KernelRoot(UnsafeCell<[usize; 512]>);
/// SAFETY：非 pub、单 hart 顺序执行，写入仅发生在启动期与 trap 分发内。
unsafe impl Sync for KernelRoot {}
/// 内核中间表（内核区 2MiB leaf ×16；**所有进程根共享**，D1 起）。
#[repr(align(4096))]
struct KernelMid(UnsafeCell<[usize; 512]>);
/// SAFETY：同 KernelRoot。
unsafe impl Sync for KernelMid {}

static KERNEL_ROOT: KernelRoot = KernelRoot(UnsafeCell::new([0; 512]));
static KERNEL_MID_KERNEL: KernelMid = KernelMid(UnsafeCell::new([0; 512]));

/// 内核共享 MMIO 中间表（Task H，D16）：root[0] → 本表（全部进程根共享——
/// 与 KERNEL_MID_KERNEL 同款共享段模式）。索引 128 = 0x10000000..0x10200000
/// 的 U=1 RW 叶（virtio MMIO 设备区）。
#[repr(align(4096))]
struct KernelMidMmio(UnsafeCell<[usize; 512]>);
/// SAFETY：同 KernelRoot。
unsafe impl Sync for KernelMidMmio {}

static KERNEL_MID_MMIO: KernelMidMmio = KernelMidMmio(UnsafeCell::new([0; 512]));

/// 每进程独立 Sv39 根表（root[2]→共享内核中间表、root[1]→本进程用户中间表）。
/// 12 槽 × 4KiB = 48KiB（内核 .bss 内，位于 0x85000000 区块，远低于镜像区）。
#[repr(align(4096))]
struct ProcRoots(UnsafeCell<[[usize; 512]; proc::MAX_PROCS]>);
/// SAFETY：同 KernelRoot —— 非 pub、单 hart 顺序执行。
unsafe impl Sync for ProcRoots {}
/// 每进程独立用户中间表（2MiB leaf 映射该进程的用户区）。
#[repr(align(4096))]
struct ProcMidsUser(UnsafeCell<[[usize; 512]; proc::MAX_PROCS]>);
/// SAFETY：同 KernelRoot。
unsafe impl Sync for ProcMidsUser {}

static PROC_ROOTS: ProcRoots = ProcRoots(UnsafeCell::new([[0; 512]; proc::MAX_PROCS]));
static PROC_MIDS_USER: ProcMidsUser = ProcMidsUser(UnsafeCell::new([[0; 512]; proc::MAX_PROCS]));

/// satp 值：MODE=8（Sv39），PPN = root >> 12。
pub fn satp_value() -> usize {
    (8usize << 60) | (&KERNEL_ROOT as *const KernelRoot as usize >> 12)
}

/// 进程 i 的独立根 satp 值（D1：各进程 satp 互异——根表 PPN 不同）。
pub fn proc_satp(i: usize) -> usize {
    let root = unsafe { &(&*PROC_ROOTS.0.get())[i] };
    (8usize << 60) | (root.as_ptr() as usize >> 12)
}

/// 用户区 2MiB 区块对齐与区间校验（VA 必须 2MiB 对齐且在 0x40000000..0x80000000）。
fn va_valid(va: usize) -> bool {
    va % MEGAPAGE == 0 && va >= USER_VBASE && va < USER_VEND
}

/// 镜像/区块 GPA 校验：2MiB 对齐、在本 workspace 窗口内、且不低于
/// IMG_HPA_MIN（首个 2MiB 属内核镜像，不得映射给进程）；**或落在共享包
/// cache 区**（D46 Task I）。PT-5：参数是 GPA，不是 HPA。
fn gpa_valid(gpa: usize) -> bool {
    gpa % MEGAPAGE == 0
        && ((gpa >= IMG_HPA_MIN && gpa + MEGAPAGE <= KERNEL_VBASE + KERNEL_VSIZE)
            || (gpa >= CACHE_VBASE && gpa + MEGAPAGE <= CACHE_VBASE + CACHE_VSIZE))
}

/// perm 位校验：bit0=R、bit1=W、bit2=X，非 0 且 ≤7。
fn perm_valid(perm: usize) -> bool {
    perm != 0 && perm <= 7
}

/// 诊断转储（内核 trap 未处理路径使用）：内核自身根 + 全部进程槽状态与
/// 用户区首区块（VA 0x40000000 段）映射，便于定位页错误归属。
pub fn diag_dump() {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let root = &*KERNEL_ROOT.0.get();
        putstr("[sos-kernel][diag] kernel root[1]=");
        puthex(root[1]);
        putstr(", root[2]=");
        puthex(root[2]);
        putstr(", satp=");
        puthex(crate::csr::read_satp());
        putstr("\n");
        for i in 0..proc::MAX_PROCS {
            let mid = &(&*PROC_MIDS_USER.0.get())[i];
            putstr("[sos-kernel][diag] proc ");
            putdec(i);
            putstr(" state=");
            putdec(proc::state(i) as usize);
            putstr(" satp=");
            puthex(proc_satp(i));
            putstr(" mid[0x000]=");
            puthex(mid[0]);
            putstr(" mid[0x001]=");
            puthex(mid[1]);
            putstr("\n");
        }
        putstr("[sos-kernel][diag] sstatus=");
        puthex(crate::csr::read_sstatus());
        putstr("\n");
    }
}

/// 构建内核自身根表并启用（写入 satp + sfence.vma）。root[1] 置空
/// （内核上下文不运行用户代码，用户映射随进程根切换）。
pub fn init() {
    // Task K（2026-08-15）+ 三模式分级（2026-08-17）：boot 读一次模式字节
    // ——此刻 satp 尚未启用（Bare 直写阶段，main.rs 先复制镜像后调本函数），
    // VA 0x89000020 经 G 阶段恒等 R|X 直读 HPA 同址。值非 'V'/'D'/'N' 一律
    // VERIFY（防御性默认）。
    // SAFETY：单 hart 顺序执行；只读一次，此后静态不变。
    unsafe {
        let byte = core::ptr::read_volatile(MODE_BYTE_ADDR as *const u8);
        *BOOT_MODE.0.get() = if byte == MODE_NORMAL || byte == MODE_DEBUG || byte == MODE_ABI {
            byte
        } else {
            b'V'
        };
    }
    // SAFETY：启动期单线程写入（见 KernelRoot 注释）。
    unsafe {
        let root = &mut *KERNEL_ROOT.0.get();
        let mid_kernel = &mut *KERNEL_MID_KERNEL.0.get();
        root.iter_mut().for_each(|p| *p = 0);
        mid_kernel.iter_mut().for_each(|p| *p = 0);

        // root[2] = 内核区中间表（非叶只写 V）
        root[2] = (&KERNEL_MID_KERNEL as *const KernelMid as usize >> 2) | PTE_V;

        // 内核区：0x85000000..0x87000000 恒等，U=0，2MB leaf ×16
        let mut addr = KERNEL_VBASE;
        let mut idx = (KERNEL_VBASE >> 21) & 0x1FF;
        let mut left = KERNEL_VSIZE / MEGAPAGE;
        while left > 0 {
            mid_kernel[idx] = (addr >> 2) | PTE_KERNEL_LEAF;
            idx += 1;
            addr += MEGAPAGE;
            left -= 1;
        }

        // D46（Task I）：cache 区 0x89000000..0x8A000000 只读映射（U=1 R，
        // 2MB leaf ×8）。与内核区同属 root[2]（vpn[2]=2）——所有进程根共享
        // 本中间表，VU 进程均可只读访问 cache VA（执行器由此直读装载 wasm
        // 模块；无 W：VU 写 cache VA = store page fault → F1b 单进程死亡）。
        let mut addr = CACHE_VBASE;
        let mut idx = (CACHE_VBASE >> 21) & 0x1FF;
        let mut left = CACHE_VSIZE / MEGAPAGE;
        while left > 0 {
            mid_kernel[idx] = (addr >> 2) | PTE_CACHE_LEAF;
            idx += 1;
            addr += MEGAPAGE;
            left -= 1;
        }

        // D50（Task J4）：RAM disk 区 0x8A000000..0x8C000000 U=1 RW 映射
        // （2MB leaf ×16，无 X——数据面）。同样追加到共享中间表：块设备
        // 服务（VU）以 VA 0x8A000000 + 块号×512 直读直写（G 阶段 A guest
        // 本区 RW，hivebase 同步映射）。全部 VU 进程共享本段。
        let mut addr = RAMDISK_VBASE;
        let mut idx = (RAMDISK_VBASE >> 21) & 0x1FF;
        let mut left = RAMDISK_VSIZE / MEGAPAGE;
        while left > 0 {
            mid_kernel[idx] = (addr >> 2) | PTE_RAMDISK_LEAF;
            idx += 1;
            addr += MEGAPAGE;
            left -= 1;
        }

        // Task H（D16）：virtio MMIO 设备区 0x10000000..0x10200000 U=1 RW
        // 映射（2MB leaf ×1，无 X——设备寄存器面）。独立共享中间表
        // KERNEL_MID_MMIO，挂 root[0]（MMIO root 索引 0 与内核区 root 索引
        // 2 不同根项）；全部 VU 进程根共享（网络渠道服务 VU 直访设备寄存器）。
        // hivebase G 阶段对 A guest 本区 RW（Task H 追加，两级映射齐备）。
        root[0] = (&KERNEL_MID_MMIO as *const KernelMidMmio as usize >> 2) | PTE_V;
        let mid_mmio = &mut *KERNEL_MID_MMIO.0.get();
        mid_mmio.iter_mut().for_each(|p| *p = 0);
        let mut mmio_idx = (MMIO_VBASE >> 21) & 0x1FF;
        let mut addr = MMIO_VBASE;
        let mut left = MMIO_VSIZE / MEGAPAGE;
        while left > 0 {
            mid_mmio[mmio_idx] = (addr >> 2) | PTE_MMIO_LEAF;
            mmio_idx += 1;
            addr += MEGAPAGE;
            left -= 1;
        }
    }

    crate::csr::write_satp(satp_value());
    unsafe {
        core::arch::asm!("sfence.vma", options(nomem, nostack, preserves_flags));
    }
}

/// 构造进程 i 的独立 Sv39 根：root[2] → 共享内核中间表、root[1] →
/// 该进程的用户中间表（清零）、root[0] → 共享 MMIO 中间表（Task H，D16——
/// 全部 VU 进程可直访设备寄存器面）。进程创建路径使用。
pub fn init_proc_root(i: usize) {
    // SAFETY：单 hart 顺序执行；i 由进程表持有（槽已占用）。
    unsafe {
        let root = &mut (&mut *PROC_ROOTS.0.get())[i];
        let mid = &mut (&mut *PROC_MIDS_USER.0.get())[i];
        root.iter_mut().for_each(|p| *p = 0);
        mid.iter_mut().for_each(|p| *p = 0);
        root[2] = (&KERNEL_MID_KERNEL as *const KernelMid as usize >> 2) | PTE_V;
        root[1] = (mid.as_ptr() as usize >> 2) | PTE_V;
        root[0] = (&KERNEL_MID_MMIO as *const KernelMidMmio as usize >> 2) | PTE_V;
    }
}

/// 销毁进程 i 的独立根（进程退出路径）：清零根表与用户中间表。
pub fn teardown_proc_root(i: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        (&mut *PROC_ROOTS.0.get())[i]
            .iter_mut()
            .for_each(|p| *p = 0);
        (&mut *PROC_MIDS_USER.0.get())[i]
            .iter_mut()
            .for_each(|p| *p = 0);
    }
    // 防御性刷新：若该根仍残留在某 TLB 中（不应发生——退出进程不再被调度），
    // 全量 sfence 清除。
    unsafe {
        core::arch::asm!("sfence.vma", options(nomem, nostack, preserves_flags));
    }
}

/// SYSCALL_MAP_BLOCK（a0=pid、a1=VA、a2=GPA、a3=perm）：在进程 pid 的用户
/// 中间表写入 2MiB leaf（U=1 + 按 perm 置 R/W/X）。返回 Error（结构化）。
/// PT-5：a2 是 GPA（workspace 窗口），不是 HPA。
pub fn map_block(pid: usize, va: usize, gpa: usize, perm: usize) -> Error {
    if !proc::is_alive(pid) {
        putstr("[sos-kernel] map_block: pid ");
        putdec(pid);
        putstr(" = InvalidPid (no such process)\n");
        return Error::InvalidPid;
    }
    if !va_valid(va) {
        putstr("[sos-kernel] map_block: pid ");
        putdec(pid);
        putstr(", VA ");
        puthex(va);
        putstr(" = InvalidArg (must be 2MiB-aligned user VA in 0x40000000..0x80000000)\n");
        return Error::InvalidArg;
    }
    if !gpa_valid(gpa) {
        putstr("[sos-kernel] map_block: pid ");
        putdec(pid);
        putstr(", GPA ");
        puthex(gpa);
        putstr(" = InvalidArg (must be 2MiB-aligned, inside workspace window or package cache region)\n");
        return Error::InvalidArg;
    }
    if !perm_valid(perm) {
        putstr("[sos-kernel] map_block: pid ");
        putdec(pid);
        putstr(", perm ");
        puthex(perm);
        putstr(" = InvalidArg (bits: R|W|X, non-zero)\n");
        return Error::InvalidArg;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let mid = &mut (&mut *PROC_MIDS_USER.0.get())[pid];
        // perm bit0=R→PTE_R、bit1=W→PTE_W、bit2=X→PTE_X（位序一致）
        mid[(va >> 21) & (MID_ENTRIES - 1)] = (gpa >> 2) | PTE_USER_COMMON | (perm << 1);
    }
    // 全量刷新：若 pid 是当前进程，新映射立即生效；其它进程不受影响。
    unsafe {
        core::arch::asm!("sfence.vma", options(nomem, nostack, preserves_flags));
    }
    // Task K（NORMAL）：map_block 成功行 = 噪音类（服务启动的常规映射），
    // NORMAL 下源头抑制；错误行（上方 InvalidPid/InvalidArg）保持可见。
    if !mode_normal() {
        putstr("[sos-kernel] map_block: pid ");
        putdec(pid);
        putstr(", VA ");
        puthex(va);
        putstr(" -> GPA ");
        puthex(gpa);
        putstr(" (2MiB, perm ");
        puthex(perm);
        putstr(")\n");
    }
    Error::Success
}

/// SYSCALL_UNMAP_BLOCK（a0=pid、a1=VA）：清除进程 pid 用户中间表的对应
/// 2MiB leaf。幂等：未映射的 VA 同样返回 Success（D1 语义）。
pub fn unmap_block(pid: usize, va: usize) -> Error {
    if !proc::is_alive(pid) {
        putstr("[sos-kernel] unmap_block: pid ");
        putdec(pid);
        putstr(" = InvalidPid (no such process)\n");
        return Error::InvalidPid;
    }
    if !va_valid(va) {
        putstr("[sos-kernel] unmap_block: pid ");
        putdec(pid);
        putstr(", VA ");
        puthex(va);
        putstr(" = InvalidArg (must be 2MiB-aligned user VA in 0x40000000..0x80000000)\n");
        return Error::InvalidArg;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let mid = &mut (&mut *PROC_MIDS_USER.0.get())[pid];
        mid[(va >> 21) & (MID_ENTRIES - 1)] = 0;
    }
    unsafe {
        core::arch::asm!("sfence.vma", options(nomem, nostack, preserves_flags));
    }
    // Task K（NORMAL）：unmap_block 成功行 = 噪音类（同 map_block 纪律）。
    if !mode_normal() {
        putstr("[sos-kernel] unmap_block: pid ");
        putdec(pid);
        putstr(", VA ");
        puthex(va);
        putstr(" cleared\n");
    }
    Error::Success
}

/// 经进程 pid 的独立根翻译用户 VA → HPA（D1 跨进程 uaccess 用）。
///
/// E5 落地后的真实边界：内核 trap 内运行在「当前进程」的根下，直接经
/// satp 访问**另一个**进程的用户 VA 会页错误（C2 共享根时代被掩盖）。
/// 本函数软件走页表：root[1] → 用户中间表 → 2MiB leaf → PPN。
/// 返回 None = 未映射/无 U 位/非用户区。HPA 落在内核 guest 区域（所有根
/// 共享内核区恒等映射），调用方以 HPA 直写，无需 SUM。
pub fn translate_user(pid: usize, va: usize) -> Option<usize> {
    if pid >= proc::MAX_PROCS || va < USER_VBASE || va >= USER_VEND {
        return None;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let root = &(&*PROC_ROOTS.0.get())[pid];
        if root[1] & PTE_V == 0 {
            return None;
        }
        let mid = &(&*PROC_MIDS_USER.0.get())[pid];
        let leaf = mid[(va >> 21) & (MID_ENTRIES - 1)];
        if leaf & PTE_V == 0 || leaf & PTE_U == 0 {
            return None;
        }
        // 2MiB leaf：HPA 基址 = (pte >> 19) << 21（PPN[2]<<28 | PPN[1]<<21）
        Some(((leaf >> 19) << 21) | (va & (MEGAPAGE - 1)))
    }
}
