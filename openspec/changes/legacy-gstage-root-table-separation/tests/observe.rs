#![allow(dead_code)]

// Host-only PTE observer. This imports the complete production MMU source;
// it does not execute guest code, CSR instructions, TLB operations, or devices.
mod context {
    pub const KERNEL_GUEST_START: usize = 0x8500_0000;
    pub const KERNEL_GUEST_SIZE: usize = 0x0200_0000;
    pub const B_GUEST_START: usize = 0x8700_0000;
    pub const B_GUEST_SIZE: usize = 0x0200_0000;
    pub const SHARED_CACHE_START: usize = 0x8900_0000;
    pub const SHARED_CACHE_SIZE: usize = 0x0100_0000;
    pub const RAMDISK_START: usize = 0x8A00_0000;
    pub const RAMDISK_SIZE: usize = 0x0200_0000;
    pub const MMIO_START: usize = 0x1000_0000;
    pub const MMIO_SIZE: usize = 0x0020_0000;
    pub const B_RAMDISK_START: usize = 0x8C00_0000;
    pub const B_RAMDISK_SIZE: usize = 0x0200_0000;
    pub const B_CLONE_START: usize = 0x8E00_0000;
    pub const B_CLONE_SIZE: usize = 0x0020_0000;
}

#[path = "../../../../crates/hivebase/src/mmu.rs"]
mod mmu;

#[repr(align(16384))]
struct Root([usize; 2048]);

#[repr(align(4096))]
struct Mid([usize; 512]);

#[repr(align(4096))]
struct Mids([Mid; 2]);

struct Tables {
    root: Box<Root>,
    mids: Box<Mids>,
}

impl Tables {
    fn new() -> Self {
        Self {
            root: Box::new(Root([0xa5; 2048])),
            mids: Box::new(Mids([Mid([0x5a; 512]), Mid([0x6b; 512])])),
        }
    }

    fn root_addr(&mut self) -> usize {
        self.root.0.as_mut_ptr() as usize
    }

    fn ram_mid_addr(&mut self) -> usize {
        self.mids.0[0].0.as_mut_ptr() as usize
    }

    fn mmio_mid_addr(&mut self) -> usize {
        self.mids.0[1].0.as_mut_ptr() as usize
    }

    fn walk(&self, gpa: usize) -> Option<(usize, usize)> {
        assert!(gpa < 1usize << 41);
        let root_idx = (gpa >> 30) & 2047;
        let root_pte = self.root.0[root_idx];
        if root_pte & 1 == 0 {
            return None;
        }
        assert_eq!(root_pte & 0x3ff, 1); // non-leaf PTE contains V only
        let mid_addr = (root_pte >> 10) << 12;
        let ram_addr = self.mids.0[0].0.as_ptr() as usize;
        let mmio_addr = self.mids.0[1].0.as_ptr() as usize;
        let mid = if mid_addr == ram_addr {
            &self.mids.0[0]
        } else if mid_addr == mmio_addr {
            &self.mids.0[1]
        } else {
            panic!("root[{root_idx}] points outside the two host middle tables: {mid_addr:#x}");
        };
        let leaf = mid.0[(gpa >> 21) & 511];
        if leaf & 1 == 0 {
            return None;
        }
        assert_ne!(leaf & 0xe, 0);
        let hpa = ((leaf >> 10) << 12) | (gpa & ((1 << 21) - 1));
        Some((hpa, leaf & 0xff))
    }

    fn build_a(&mut self) {
        let (root, ram_mid) = (self.root_addr(), self.ram_mid_addr());
        unsafe {
            mmu::build_identity_map(
                root,
                ram_mid,
                context::KERNEL_GUEST_START,
                context::KERNEL_GUEST_SIZE,
            );
            mmu::build_shared_map(
                root,
                ram_mid,
                context::SHARED_CACHE_START,
                context::SHARED_CACHE_SIZE,
            );
            mmu::build_ramdisk_map(root, ram_mid, context::RAMDISK_START, context::RAMDISK_SIZE);
            mmu::build_mmio_map(root, ram_mid, context::MMIO_START, context::MMIO_SIZE);
        }
    }

    fn build_b(&mut self) {
        let (root, ram_mid) = (self.root_addr(), self.ram_mid_addr());
        unsafe {
            mmu::build_offset_map(
                root,
                ram_mid,
                context::KERNEL_GUEST_START,
                context::B_GUEST_START,
                context::B_GUEST_SIZE,
            );
            mmu::build_bclone_map(root, ram_mid);
            mmu::build_shared_map(
                root,
                ram_mid,
                context::SHARED_CACHE_START + context::B_CLONE_SIZE,
                context::SHARED_CACHE_SIZE - context::B_CLONE_SIZE,
            );
            mmu::build_bramdisk_map(root, ram_mid);
            mmu::build_mmio_map(root, ram_mid, context::MMIO_START, context::MMIO_SIZE);
        }
    }
}

#[test]
fn a_and_b_keep_expected_maps_without_cross_window_aliases() {
    let mut a = Tables::new();
    a.build_a();
    assert_eq!(a.walk(0x8500_0123), Some((0x8500_0123, 0xdf)));
    assert_eq!(a.walk(0x8900_0123), Some((0x8900_0123, 0xdb)));
    assert_eq!(a.walk(0x8a00_0123), Some((0x8a00_0123, 0xd7)));
    assert_eq!(a.walk(0x1000_0123), Some((0x1000_0123, 0xd7)));
    assert_eq!(a.walk(0x0500_0123), None);
    assert_eq!(a.walk(0x9000_0123), None);
    assert_eq!(a.root.0[0] & !0x3ff, a.mmio_mid_addr() >> 2);
    assert_eq!(a.root.0[2] & !0x3ff, a.ram_mid_addr() >> 2);
    assert_ne!(a.root.0[0] & !0x3ff, a.root.0[2] & !0x3ff);

    let mut b = Tables::new();
    b.build_b();
    assert_eq!(b.walk(0x8500_0123), Some((0x8700_0123, 0xdf)));
    assert_eq!(b.walk(0x8900_0123), Some((0x8e00_0123, 0xdb)));
    assert_eq!(b.walk(0x8920_0123), Some((0x8920_0123, 0xdb)));
    assert_eq!(b.walk(0x8a00_0123), Some((0x8c00_0123, 0xd7)));
    assert_eq!(b.walk(0x1000_0123), Some((0x1000_0123, 0xd7)));
    assert_eq!(b.walk(0x0500_0123), None);
    assert_eq!(b.walk(0x9000_0123), None);
    assert_eq!(b.root.0[0] & !0x3ff, b.mmio_mid_addr() >> 2);
    assert_eq!(b.root.0[2] & !0x3ff, b.ram_mid_addr() >> 2);
}

#[test]
fn ram_unmap_does_not_change_mmio_or_neighboring_ram() {
    let mut t = Tables::new();
    t.build_a();
    let ram_mid = t.ram_mid_addr();
    unsafe {
        mmu::unmap_frame(ram_mid, context::KERNEL_GUEST_START);
    }
    assert_eq!(t.walk(context::KERNEL_GUEST_START), None);
    assert_eq!(
        t.walk(context::KERNEL_GUEST_START + 0x20_0000),
        Some((0x8520_0000, 0xdf))
    );
    assert_eq!(
        t.walk(context::MMIO_START),
        Some((context::MMIO_START, 0xd7))
    );
    unsafe {
        mmu::map_frame(
            t.root_addr(),
            ram_mid,
            context::KERNEL_GUEST_START,
            context::B_GUEST_START,
        );
    }
    assert_eq!(
        t.walk(context::KERNEL_GUEST_START),
        Some((context::B_GUEST_START, 0xdf))
    );
    assert_eq!(t.walk(0x0500_0000), None);
    assert_eq!(
        t.walk(context::MMIO_START),
        Some((context::MMIO_START, 0xd7))
    );
}

#[test]
fn reinitializing_clears_both_middle_tables() {
    let mut t = Tables::new();
    t.build_a();
    assert_eq!(
        t.walk(context::KERNEL_GUEST_START),
        Some((context::KERNEL_GUEST_START, 0xdf))
    );
    assert_eq!(
        t.walk(context::MMIO_START),
        Some((context::MMIO_START, 0xd7))
    );

    let (root, ram_mid) = (t.root_addr(), t.ram_mid_addr());
    unsafe {
        mmu::build_identity_map(
            root,
            ram_mid,
            context::KERNEL_GUEST_START,
            context::KERNEL_GUEST_SIZE,
        );
    }
    assert_eq!(t.root.0[0], 0);
    assert_eq!(t.walk(context::MMIO_START), None);
    assert_eq!(t.walk(0x9000_0000), None);
    assert_eq!(
        t.walk(context::KERNEL_GUEST_START),
        Some((context::KERNEL_GUEST_START, 0xdf))
    );
    assert!(t.mids.0[0].0.iter().any(|pte| *pte != 0));
    assert!(t.mids.0[1].0.iter().all(|pte| *pte == 0));
}
