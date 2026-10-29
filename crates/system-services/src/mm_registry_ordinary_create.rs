//! Actual ordinary creator drive after the original Begin. This is deliberately
//! an extension of the original MM operation: all replay evidence, the one staging
//! page, and any prepared result stay in that operation.
use super::*;
use crate::mm_ordinary_input::Error;
use runtime_native::trap::{ControlBufferSnapshot, KernelCallError, KernelCallSuccess, TrapCall};
use shared::memory_control_ordinary::{
    MemoryControlOrdinaryFillRequest as Fill,
    MemoryControlOrdinaryPrepareLayoutRequest as PrepareLayout,
    MemoryControlOrdinaryPreparePageRequest as PreparePage,
    MemoryControlOrdinarySealLayoutRequest as SealLayout,
    MemoryControlOrdinarySealOutputRequest as SealOutput,
    MemoryControlOrdinaryWindowKind as WindowKind, MemoryControlOrdinaryWindowRequest as Window,
};

const PAGE: u64 = layout_core::PAGE_SIZE;
// Exact replay is the only retry. This covers the original bounded creator work plus
// a finite allowance for unknown completion receipts; it never creates a new request.
const UNKNOWN_REPLAY_ALLOWANCE: usize = 32;

impl MmOrdinaryOperation {
    /// Complete the original checked layout through the retained ordinary creator.
    ///
    /// # Safety
    /// `execute` must synchronously execute one current MM syscall and must preserve the
    /// supplied page staging range until that syscall returns. The caller retains this
    /// operation across all known and unknown outcomes and drives its original Cancel path
    /// after an error.
    pub unsafe fn complete_checked_layout_with(
        &mut self,
        approved: shared::startup_abi::PackageBootProvisioning<'_>,
        selection: shared::boot_native_source::BootNativeSourceSelection,
        deadline: shared::kernel_abi::AbsoluteDeadline,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<shared::memory_service::MmOrdinaryPreparedMetadata, Error> {
        if let Some((_, metadata)) = self.prepared_result() {
            return Ok(metadata);
        }
        if !self.begin_attempted
            || self.creator_key == 0
            || self.creator_phase != Some(Phase::Building)
            || self.cancel_requested
            || self.prepared_address_space.is_some()
        {
            return Err(Error::Input);
        }
        let deadline = self
            .initial_stack_deadline(deadline)
            .map_err(|_| Error::Input)?;
        self.check_startup_binding()?;
        let Self {
            inputs,
            header,
            user_scope,
            launch,
            creator_key,
            address_space,
            checked_layout,
            initial_stack,
            cancel_requested,
            ..
        } = self;

        let completed = crate::mm_ordinary_input::with_checked_plan_for_scope(
            approved,
            selection,
            shared::native_action::NativeTargetReference::parse(&header.target)
                .map_err(|_| Error::Input)?,
            &inputs[0],
            &inputs[1],
            &inputs[2],
            &inputs[3],
            *user_scope,
            |plan, checked| {
                let layout = checked_layout.as_mut().ok_or(Error::Input)?;
                if !layout.placed
                    || checked.projection() != layout.projection
                    || layout.startup_bytes != inputs[4].len()
                    || address_space.is_none()
                {
                    return Err(Error::Input);
                }
                let identity = address_space.ok_or(Error::Input)?;
                let stack = initial_stack.ok_or(Error::Input)?;
                if stack.address_space != identity {
                    return Err(Error::Input);
                }
                let entry_contract = checked.check_startup_data(&inputs[4])?
                    .header().entry_contract;

                // This is the same checked placement retained before Begin. It is a
                // borrowed view; it allocates no second image or page-sized buffer.
                let placement = plan.place(&layout.bases).map_err(|_| Error::Input)?;
                let window_count = layout.windows.len();
                let extra=2+usize::from(layout.environment.is_some());
                if window_count == 0 || window_count > 16-extra {
                    return Err(Error::Capacity);
                }
                let startup_slot = window_count;
                let stack_slot = window_count + 1;
                let environment_slot=layout.environment.as_ref().map(|_|window_count+2);
                let mut mapping_ids = [0u64; 16];
                let mut bases = [0u64; 16];
                let mut layout_generation = 0u64;

                for (slot, window) in layout.windows.iter().copied().enumerate() {
                    if window.bytes == 0 || window.bytes % PAGE != 0 {
                        return Err(Error::Input);
                    }
                    let pages = window.bytes / PAGE;
                    let placement_base = layout.bases[usize::from(window.member)]
                        .checked_add(window.offset)
                        .ok_or(Error::Input)?;
                    let (kind, window_base, hash) = match window.kind {
                        checked_layout::ImageKind::SealedOutput => {
                            let kind = if window.flags & 1 != 0 {
                                WindowKind::OutputRX
                            } else {
                                WindowKind::OutputRO
                            };
                            let bytes = window.output_hash.ok_or(Error::Input)?;
                            (kind, 0, hash_words(bytes))
                        }
                        checked_layout::ImageKind::PrivateImage => {
                            (WindowKind::PrivateImage, placement_base, [0; 4])
                        }
                        checked_layout::ImageKind::ZeroedPrivate => {
                            (WindowKind::ZeroedPrivate, placement_base, [0; 4])
                        }
                    };
                    let request = Window {
                        creator_key: *creator_key,
                        slot: slot as u64,
                        kind,
                        base: window_base,
                        pages,
                        guard_low_pages: 0,
                        guard_high_pages: 0,
                        hash,
                        security_class: window.security_class,
                    };
                    let result = retry_words(
                        request.words().map_err(kernel_status)?,
                        retry_budget(pages),
                        deadline,
                        execute,
                        |words| words[0] != 0 && words[1] != 0 && words[2] == pages,
                    )?;
                    mapping_ids[slot] = result[0];
                    for bulk in layout.bulk_windows.iter_mut().flatten() {
                        if bulk.window_slot == slot { bulk.mapping_id = Some(result[0]); }
                    }
                    if result[0] == 0 {
                        return Err(Error::Input);
                    }
                    if layout_generation != 0 && layout_generation != result[1] {
                        return Err(Error::Input);
                    }
                    layout_generation = result[1];
                    // Output's create request deliberately has base=0. Its actual GVA
                    // still comes from this same checked MM placement for PrepareLayout.
                    bases[slot] = placement_base;

                    for page_index in 0..pages {
                        let zero = window.kind == checked_layout::ImageKind::ZeroedPrivate;
                        if !zero {
                            placement
                                .materialize_page(
                                    window.member,
                                    window.offset + page_index * PAGE,
                                    &mut layout.staging,
                                )
                                .map_err(|_| Error::Input)?;
                        }
                        let fill = Fill {
                            creator_key: *creator_key,
                            slot: slot as u64,
                            page_index,
                            staging_va: if zero {
                                0
                            } else {
                                layout.staging.as_ptr() as u64
                            },
                            bytes: if zero { 0 } else { PAGE },
                        };
                        expect_exact(
                            fill.words().map_err(kernel_status)?,
                            retry_budget(1),
                            deadline,
                            execute,
                            [*creator_key, slot as u64, page_index],
                        )?;
                    }
                    if matches!(kind, WindowKind::OutputRO | WindowKind::OutputRX) {
                        let seal = SealOutput {
                            creator_key: *creator_key,
                            slot: slot as u64,
                        };
                        expect_exact(
                            seal.words().map_err(kernel_status)?,
                            retry_budget(pages),
                            deadline,
                            execute,
                            [*creator_key, slot as u64, 0],
                        )?;
                    }
                }

                let startup_region = layout.startup_region.ok_or(Error::Input)?;
                let startup_hash = layout.startup_hash.ok_or(Error::Input)?;
                let startup_pages = layout.startup_pages();
                let startup_window = Window {
                    creator_key: *creator_key,
                    slot: startup_slot as u64,
                    kind: WindowKind::OutputRO,
                    base: 0,
                    pages: startup_pages,
                    guard_low_pages: 0,
                    guard_high_pages: 0,
                    hash: hash_words(startup_hash),
                    security_class: shared::memory_security::MemorySecurityClass::Ordinary,
                };
                let startup_result = retry_words(
                    startup_window.words().map_err(kernel_status)?,
                    retry_budget(startup_pages),
                    deadline,
                    execute,
                    |words| words[0] != 0 && words[1] != 0 && words[2] == startup_pages,
                )?;
                mapping_ids[startup_slot] = startup_result[0];
                if layout_generation != 0 && layout_generation != startup_result[1] {
                    return Err(Error::Input);
                }
                layout_generation = startup_result[1];
                for page_index in 0..startup_pages {
                    layout.stage_startup_page(&inputs[4], page_index)?;
                    expect_exact(
                    Fill {
                        creator_key: *creator_key,
                        slot: startup_slot as u64,
                        page_index,
                        staging_va: layout.staging.as_ptr() as u64,
                        bytes: PAGE,
                    }
                    .words()
                    .map_err(kernel_status)?,
                    retry_budget(1),
                    deadline,
                    execute,
                    [*creator_key, startup_slot as u64, page_index],
                    )?;
                }
                expect_exact(
                    SealOutput {
                        creator_key: *creator_key,
                        slot: startup_slot as u64,
                    }
                    .words()
                    .map_err(kernel_status)?,
                    retry_budget(startup_pages),
                    deadline,
                    execute,
                    [*creator_key, startup_slot as u64, 0],
                )?;
                bases[startup_slot] = startup_region.start();

                let stack_window = Window {
                    creator_key: *creator_key,
                    slot: stack_slot as u64,
                    kind: WindowKind::Stack,
                    base: stack.region.start(),
                    pages: INITIAL_STACK_PAGES,
                    guard_low_pages: 1,
                    guard_high_pages: 1,
                    hash: [0; 4],
                    security_class: layout.memory_profile.map_or(shared::memory_security::MemorySecurityClass::Ordinary, |profile| profile.stack_security_class),
                };
                let stack_result = retry_words(
                    stack_window.words().map_err(kernel_status)?,
                    retry_budget(INITIAL_STACK_PAGES),
                    deadline,
                    execute,
                    |words| words[0] != 0 && words[1] != 0 && words[2] == INITIAL_STACK_PAGES,
                )?;
                mapping_ids[stack_slot] = stack_result[0];
                if layout_generation != 0 && layout_generation != stack_result[1] {
                    return Err(Error::Input);
                }
                layout_generation = stack_result[1];
                layout.staging.fill(0);
                for page_index in 0..INITIAL_STACK_PAGES {
                    expect_exact(
                        Fill {
                            creator_key: *creator_key,
                            slot: stack_slot as u64,
                            page_index,
                            staging_va: layout.staging.as_ptr() as u64,
                            bytes: PAGE,
                        }
                        .words()
                        .map_err(kernel_status)?,
                        retry_budget(1),
                        deadline,
                        execute,
                        [*creator_key, stack_slot as u64, page_index],
                    )?;
                }
                bases[stack_slot] = stack.region.start();
                if let Some(slot)=environment_slot{
                    let env=layout.environment.as_ref().ok_or(Error::Input)?;
                    let region=env.region.ok_or(Error::Input)?;let hash=env.hash.ok_or(Error::Input)?;
                    let window=Window{creator_key:*creator_key,slot:slot as u64,kind:WindowKind::OutputRO,base:0,pages:1,guard_low_pages:0,guard_high_pages:0,hash:hash_words(hash),security_class:shared::memory_security::MemorySecurityClass::Ordinary};
                    let result=retry_words(window.words().map_err(kernel_status)?,retry_budget(1),deadline,execute,|w|w[0]!=0&&w[1]==layout_generation&&w[2]==1)?;
                    mapping_ids[slot]=result[0];bases[slot]=region.start();layout.stage_environment_page()?;
                    expect_exact(Fill{creator_key:*creator_key,slot:slot as u64,page_index:0,staging_va:layout.staging.as_ptr()as u64,bytes:PAGE}.words().map_err(kernel_status)?,retry_budget(1),deadline,execute,[*creator_key,slot as u64,0])?;
                    expect_exact(SealOutput{creator_key:*creator_key,slot:slot as u64}.words().map_err(kernel_status)?,retry_budget(1),deadline,execute,[*creator_key,slot as u64,0])?;
                }


                let prepare_layout = PrepareLayout {
                    creator_key: *creator_key,
                    bases,
                };
                expect_exact(
                    prepare_layout.words().map_err(kernel_status)?,
                    retry_budget((window_count+extra)as u64),
                    deadline,
                    execute,
                    [*creator_key, (window_count+extra)as u64, 0],
                )?;

                for (slot, window) in layout.windows.iter().enumerate() {
                    for page_index in 0..window.bytes / PAGE {
                        expect_exact(
                            PreparePage {
                                creator_key: *creator_key,
                                slot: slot as u64,
                                page_index,
                            }
                            .words()
                            .map_err(kernel_status)?,
                            retry_budget(1),
                            deadline,
                            execute,
                            [*creator_key, slot as u64, page_index],
                        )?;
                    }
                }
                for (slot, pages) in [(startup_slot, startup_pages), (stack_slot, INITIAL_STACK_PAGES),(environment_slot.unwrap_or(stack_slot),u64::from(environment_slot.is_some()))] {
                    for page_index in 0..pages {
                        expect_exact(
                        PreparePage {
                            creator_key: *creator_key,
                            slot: slot as u64,
                            page_index,
                        }
                        .words()
                        .map_err(kernel_status)?,
                        retry_budget(1),
                        deadline,
                        execute,
                        [*creator_key, slot as u64, page_index],
                    )?;
                    }
                }

                let mut entry = None;
                for (member_index, member) in plan.members().iter().enumerate() {
                    if member.abi().roles & shared::native_notes::ROLE_ENTRY == 0 {
                        continue;
                    }
                    if member.abi().entry_contract != entry_contract.bytes()
                        || shared::native_profile::check(&member.abi()).is_err()
                    {
                        return Err(Error::Input);
                    }
                    let entry_va = member.recipe().entry().ok_or(Error::Input)?;
                    if entry.replace((member_index, entry_va)).is_some() {
                        return Err(Error::Input);
                    }
                }
                let (entry_member, entry_va) = entry.ok_or(Error::Input)?;
                let mut entry_slot = None;
                let mut entry_offset = 0;
                for (slot, window) in layout.windows.iter().enumerate() {
                    if usize::from(window.member) == entry_member
                        && entry_va >= window.offset
                        && entry_va
                            < window
                                .offset
                                .checked_add(window.bytes)
                                .ok_or(Error::Input)?
                    {
                        if entry_slot.is_some() {
                            return Err(Error::Input);
                        }
                        entry_slot = Some(slot);
                        entry_offset = entry_va - window.offset;
                    }
                }
                let entry_slot = entry_slot.ok_or(Error::Input)?;

                let seal_generation = *creator_key;
                let mut initial_bulk_windows = [None; shared::memory_control_ordinary::MAX_ORDINARY_INITIAL_BULK_WINDOWS];
                let mut initial_bulk_count = 0;
                for bulk in layout.bulk_windows.iter().flatten().copied() {
                    let shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } = bulk.binding.policy.backing else {
                        continue;
                    };
                    initial_bulk_windows[initial_bulk_count] = Some(
                        shared::memory_control_ordinary::MemoryControlOrdinaryBulkWindow {
                            profile_key: bulk.binding.policy.profile_key,
                            slot: bulk.window_slot as u16,
                            owner_member: member,
                            owner_offset: offset,
                        },
                    );
                    initial_bulk_count += 1;
                }
                let seal = SealLayout {
                    creator_key: *creator_key,
                    seal_generation,
                    startup_slot: startup_slot as u64,
                    startup_offset: 0,
                    startup_bytes: layout.startup_bytes as u32,
                    environment_slot: environment_slot.map(|s|s as u64),
                    window_start: ORDINARY_LAYOUT_START,
                    window_end: shared::boot_policy::SV39_USER_HALF_END,
                    entropy_quality: stack.entropy_quality as u64,
                    abi_revision: shared::startup_abi::STARTUP_ABI_REVISION as u64,
                    bulk_windows: initial_bulk_windows,
                };
                let result = retry_words(
                    seal.words().map_err(kernel_status)?,
                    retry_budget((window_count+extra)as u64),
                    deadline,
                    execute,
                    |words| words[0] != 0 && words[1] == seal_generation && words[2] != 0,
                )?;
                let as_handle = RawHandle::from_raw_unchecked(result[0]);
                if as_handle
                    .decode()
                    .is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::AddressSpace)
                    || result[1] == 0
                    || result[2] == 0
                    || result[2] > u64::from(u32::MAX)
                    || result[2] != layout_generation
                {
                    return Err(Error::Input);
                }
                // The exact checked RV64/NATIVE_ABI/featureless/eager-PIC-no-TLS profile
                // has the existing RISC-V LP64 integer ABI contract. Keep this explicit
                // profile mapping; any future profile needs its own checked branch.
                let execution_class = shared::kernel_abi::ExecutionClass::NativeRv64Integer;
                let start_words = [
                    header.package_instance,
                    *launch,
                    header.assembly_revision,
                    u64::from(shared::kernel_abi::KERNEL_ABI_REVISION)
                        | ((execution_class as u64) << 32),
                    mapping_ids[entry_slot],
                    entry_offset,
                    mapping_ids[stack_slot],
                    INITIAL_STACK_PAGES * PAGE - 16,
                    0,
                    0,
                    0,
                ];
                let metadata = shared::memory_service::MmOrdinaryPreparedMetadata {
                    creator_key: *creator_key,
                    address_space: identity,
                    seal_generation: result[1],
                    layout_generation: result[2] as u32,
                    start_words,
                };
                metadata.validate().map_err(|_| Error::Input)?;
                Ok((metadata, as_handle))
            },
        );

        match completed {
            Ok((metadata, as_handle)) => {
                self.prepared_metadata = Some(metadata);
                self.prepared_address_space = Some(as_handle);
                self.stack_attempted = true;
                *cancel_requested = false;
                Ok(metadata)
            }
            Err(error) => {
                *cancel_requested = true;
                Err(error)
            }
        }
    }
}

fn retry_budget(pages: u64) -> usize {
    usize::try_from(pages)
        .unwrap_or(usize::MAX / 2)
        .saturating_add(6)
        .saturating_add(UNKNOWN_REPLAY_ALLOWANCE)
        .max(1)
}

fn hash_words(hash: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|index| {
        u64::from_le_bytes(hash[index * 8..index * 8 + 8].try_into().unwrap())
    })
}

fn retry_words(
    words: [u64; shared::memory_control_ordinary::MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS],
    attempts: usize,
    deadline: shared::kernel_abi::AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    success: impl Fn([u64; 3]) -> bool,
) -> Result<[u64; 3], Error> {
    for _ in 0..attempts {
        match invoke_words(words, deadline, execute) {
            Ok(result) if success(result) => return Ok(result),
            Ok(_) => return Err(Error::Input),
            Err(error) if retryable(error) => {}
            Err(error) => return Err(Error::Kernel(error)),
        }
    }
    Err(Error::Kernel(KernelCallError::Kernel(
        shared::kernel_abi::KernelStatus::WouldBlock,
    )))
}

fn expect_exact(
    words: [u64; shared::memory_control_ordinary::MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS],
    attempts: usize,
    deadline: shared::kernel_abi::AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    expected: [u64; 3],
) -> Result<(), Error> {
    retry_words(words, attempts, deadline, execute, |actual| {
        actual == expected
    })?;
    Ok(())
}

fn retryable(error: KernelCallError) -> bool {
    matches!(
        error,
        KernelCallError::Kernel(shared::kernel_abi::KernelStatus::WouldBlock)
            | KernelCallError::NonCanonicalFailure(shared::kernel_abi::KernelStatus::WouldBlock)
            | KernelCallError::UnknownKernelStatus(_)
    )
}

fn kernel_status(status: shared::kernel_abi::KernelStatus) -> Error {
    Error::Kernel(KernelCallError::Kernel(status))
}

fn invoke_words(
    words: [u64; shared::memory_control_ordinary::MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS],
    deadline: shared::kernel_abi::AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<[u64; 3], KernelCallError> {
    let mut bytes =
        [0u8; shared::memory_control_ordinary::MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS * 8];
    for (index, word) in words.into_iter().enumerate() {
        bytes[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    let snapshot_call = TrapCall::snapshot_control_buffer(
        shared::system_boot::mm_process_self_handle(),
        bytes.as_ptr() as u64,
        bytes.len() as u64,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    let snapshot = execute(snapshot_call)
        .and_then(|result| ControlBufferSnapshot::from_call_success(result, bytes.len() as u64))?;
    let call = TrapCall::memory_control_ordinary_creator(
        shared::system_boot::mm_memory_control_handle(),
        snapshot.handle(),
        deadline,
    );
    let result = match call {
        Ok(call) => execute(call),
        Err(status) => Err(KernelCallError::Kernel(status)),
    };
    // Close is a fatal MM contract boundary. The same snapshot is used by exactly one
    // action, and a failed Close must not be converted into an action retry with a new
    // descriptor. On ScriptOS close_snapshot fail-stops; host callers receive that error.
    close_snapshot(snapshot, execute)?;
    result.map(|success| success.words)
}

fn close_snapshot(
    snapshot: ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let call = TrapCall::close_control_buffer(snapshot.handle()).map_err(KernelCallError::Kernel);
    let closed = call
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty);
    match closed {
        Ok(()) => Ok(()),
        Err(error) => {
            #[cfg(target_os = "scriptos")]
            {
                let _ = error;
                runtime_native::entry_contract_failure();
            }
            #[cfg(not(target_os = "scriptos"))]
            {
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_close_failure_is_terminal_for_the_exact_snapshot_and_overrides_action_error() {
        let buffer = RawHandle::new(7, 1, shared::kernel_abi::HandleType::Buffer).unwrap();
        let mut calls = 0;
        let mut execute = |_: TrapCall| {
            let result = match calls {
                0 => Ok(KernelCallSuccess {
                    words: [buffer.raw(), 15 * 8, 0],
                }),
                1 => Err(KernelCallError::Kernel(
                    shared::kernel_abi::KernelStatus::ResourceExhausted,
                )),
                2 => Err(KernelCallError::Kernel(
                    shared::kernel_abi::KernelStatus::WouldBlock,
                )),
                _ => panic!("no new descriptor or action may follow a failed Close"),
            };
            calls += 1;
            result
        };

        let result = invoke_words(
            [0; shared::memory_control_ordinary::MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS],
            shared::kernel_abi::AbsoluteDeadline::new(10, 1),
            &mut execute,
        );

        assert_eq!(calls, 3, "one snapshot, one action, then one Close");
        assert_eq!(
            result,
            Err(KernelCallError::Kernel(
                shared::kernel_abi::KernelStatus::WouldBlock,
            )),
            "unconfirmed Close must prevent replaying the action"
        );
    }
}
