//! Production current-AddressSpace uaccess adapter。
//!
//! 公开 wire 不会到达这里；调用方必须先从 lifecycle authority 取得一次性的
//! [`CurrentUserRangePermit`]。底层汇编只在 exact 用户访存指令周围设置
//! `sscratch=1`，由 trap entry 把该指令的 access/page fault 收束成失败返回。

use crate::lifecycle::{CurrentUserAccess, CurrentUserRangePermit};
use shared::kernel_abi::KernelStatus;

const COPY_FROM_USER: usize = 0;
const COPY_TO_USER: usize = 1;

#[cfg(target_arch = "riscv64")]
#[inline(always)]
unsafe fn outer_trap_is_ecall() -> bool {
    let sepc: usize;
    let scause: usize;
    core::arch::asm!(
        "csrr {sepc}, sepc",
        "csrr {scause}, scause",
        sepc = out(reg) sepc,
        scause = out(reg) scause,
        options(nostack)
    );
    scause == 8 && sepc != 0 && sepc & 1 == 0 && crate::vm::is_canonical_va(sepc as u64)
}

#[cfg(not(target_arch = "riscv64"))]
#[inline(always)]
unsafe fn outer_trap_is_ecall() -> bool {
    true
}

/// 消费一个 exact readable permit，把当前 AddressSpace 的 bytes 复制到 kernel slice。
/// permit 与 slice 不一致属于调用方内部错误；用户访存 fault 统一收束为
/// `InvalidUserBuffer`，不会进入 pager。
#[allow(dead_code)]
#[doc(hidden)]
pub fn copy_from_current_user(
    permit: CurrentUserRangePermit<'_>,
    output: &mut [u8],
) -> Result<(), KernelStatus> {
    if permit.access() != CurrentUserAccess::Read || permit.bytes() != output.len() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let user = usize::try_from(permit.local_va()).map_err(|_| KernelStatus::InvalidDescriptor)?;
    // SAFETY：permit 已证明 current satp 下完整 range 为 readable U=1 resident leaf；
    // output 是同一调用期间独占的 kernel slice。汇编会在 success/fault 两条路径清
    // SUM/sscratch，且只把 exact 用户 load fault 转成非零返回。
    #[cfg(target_arch = "riscv64")]
    if !unsafe { outer_trap_is_ecall() } {
        return Err(KernelStatus::OperationDenied);
    }
    let outcome = unsafe {
        __scriptos_uaccess_copy(
            output.as_mut_ptr(),
            user as *mut u8,
            output.len(),
            COPY_FROM_USER,
        )
    };
    if outcome == 0 {
        Ok(())
    } else {
        Err(KernelStatus::InvalidUserBuffer)
    }
}

/// 消费一个 exact writable permit，把 kernel slice 复制到当前 AddressSpace。
/// 正式 AuditDrain 在完整 copy 成功后才消费 source；Receive/TakeResult 的
/// revision/body 分段发布使用 `copy_to_current_user_part`。
#[doc(hidden)]
pub fn copy_to_current_user(
    permit: CurrentUserRangePermit<'_>,
    input: &[u8],
) -> Result<(), KernelStatus> {
    if permit.bytes() != input.len() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    copy_to_current_user_part(&permit, 0, input)
}

/// Copy one bounded subrange while retaining the same exact range permit across publication.
/// Receive/TakeResult first invalidate the revision and copy the body, then publish the final
/// revision after their kernel commit under the same lifecycle/runtime gate. FaultReceive writes
/// its final revision before marking the fault delivered; AuditDrain uses the complete-copy entry.
#[doc(hidden)]
pub fn copy_to_current_user_part(
    permit: &CurrentUserRangePermit<'_>,
    offset: usize,
    input: &[u8],
) -> Result<(), KernelStatus> {
    if permit.access() != CurrentUserAccess::Write
        || input.is_empty()
        || offset
            .checked_add(input.len())
            .is_none_or(|end| end > permit.bytes())
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let offset = u64::try_from(offset).map_err(|_| KernelStatus::InvalidDescriptor)?;
    let local_va = permit
        .local_va()
        .checked_add(offset)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let user = usize::try_from(local_va).map_err(|_| KernelStatus::InvalidDescriptor)?;
    // SAFETY：permit 已证明 current satp 下完整 range 为 writable U=1 resident leaf；
    // input 在调用期间不可变。汇编只把 exact 用户 store fault 转成非零返回。
    #[cfg(target_arch = "riscv64")]
    if !unsafe { outer_trap_is_ecall() } {
        return Err(KernelStatus::OperationDenied);
    }
    let outcome = unsafe {
        __scriptos_uaccess_copy(
            input.as_ptr() as *mut u8,
            user as *mut u8,
            input.len(),
            COPY_TO_USER,
        )
    };
    if outcome == 0 {
        Ok(())
    } else {
        Err(KernelStatus::InvalidUserBuffer)
    }
}

extern "C" {
    fn __scriptos_uaccess_copy(
        kernel: *mut u8,
        user: *mut u8,
        bytes: usize,
        direction: usize,
    ) -> usize;
}
