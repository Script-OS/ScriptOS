//! Ordinary PM custody: one capability cache, one cursor, and immutable per-row death facts.
//! ACK releases the Kernel slot; it never releases these bytes or the local Coord capability.
use core::{mem::MaybeUninit, ptr};
use runtime_native::trap::{
    decode_process_completion_ack, decode_process_completion_record, KernelCallError,
    KernelCallSuccess, ProcessReclaimResult, StartTargetProcessResult, TrapCall,
};
use shared::{completion_record::COMPLETION_RECORD_BYTES,
    kernel_abi::{AbsoluteDeadline, KernelStatus, ProcessCompletionAckOutcome, ProcessReclaimPhase}};

pub const ORDINARY_RECLAIM_TARGET_CAPACITY: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrdinaryLifetimeBinding {
    AssemblyManaged,
    BoundToLauncher(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalEntry {
    pub sequence: u64,
    pub exit: u64,
    pub generation: u32,
    pub outcome: Option<ProcessCompletionAckOutcome>,
}

/// No capability mirror: rows address the original cache positions. Only accepted rows may
/// borrow their initialized bytes. A row is released only after durable consumption and known Close.
pub struct OrdinaryCompletionJournal<const N: usize> {
    rows: [Option<JournalEntry>; N],
    bodies: MaybeUninit<[[u8; COMPLETION_RECORD_BYTES]; N]>,
    last_sequence: u64,
}

impl<const N: usize> OrdinaryCompletionJournal<N> {
    /// Initialize only the small metadata in its final caller-owned storage. The bank's field
    /// type permits uninitialized bytes, so forming Self does not assert any body is initialized.
    pub fn initialize(storage: &mut MaybeUninit<Self>) -> &mut Self {
        unsafe {
            let p = storage.as_mut_ptr();
            ptr::addr_of_mut!((*p).rows).write([None; N]);
            ptr::addr_of_mut!((*p).last_sequence).write(0);
            &mut *p
        }
    }

    pub fn entry(&self, index: usize) -> Option<JournalEntry> {
        self.rows.get(index).copied().flatten()
    }

    pub fn record(&self, index: usize) -> Option<&[u8; COMPLETION_RECORD_BYTES]> {
        self.entry(index)?;
        // Only this accepted row was written before its marker. Never assume the full bank
        // initialized, and never first form a reference to that partly uninitialized array.
        Some(unsafe { &*self.bodies.as_ptr().cast::<[u8; COMPLETION_RECORD_BYTES]>().add(index) })
    }

    fn accept(&mut self, index: usize, exit: u64, generation: u32,
        bytes: &[u8; COMPLETION_RECORD_BYTES]) -> Result<bool, KernelCallError>
    {
        if index >= N || self.rows[index].is_some() {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let sequence = self.last_sequence.checked_add(1)
            .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))?;
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(),
                self.bodies.as_mut_ptr().cast::<[u8; COMPLETION_RECORD_BYTES]>().add(index).cast::<u8>(),
                COMPLETION_RECORD_BYTES);
        }
        self.rows[index] = Some(JournalEntry { sequence, exit, generation, outcome: None });
        self.last_sequence = sequence;
        Ok(self.rows.iter().all(Option::is_some))
    }
}

/// The original target rows and their fact bank have one caller-owned lifetime. No heap or
/// global journal, and no by-value construction of the 40 KiB body bank.
pub struct OrdinaryReclaimCache<const N: usize> {
    pub targets: [Option<StartTargetProcessResult>; N],
    bindings: [Option<OrdinaryLifetimeBinding>; N],
    stop_issued: [bool; N],
    pub journal: OrdinaryCompletionJournal<N>,
    last_consumed: Option<CompletionConsumeReceipt>,
}

impl<const N: usize> OrdinaryReclaimCache<N> {
    pub fn initialize(storage: &mut MaybeUninit<Self>) -> &mut Self {
        unsafe {
            let p = storage.as_mut_ptr();
            ptr::addr_of_mut!((*p).targets).write([None; N]);
            ptr::addr_of_mut!((*p).bindings).write([None; N]);
            ptr::addr_of_mut!((*p).stop_issued).write([false; N]);
            ptr::addr_of_mut!((*p).last_consumed).write(None);
            OrdinaryCompletionJournal::initialize(
                &mut *ptr::addr_of_mut!((*p).journal).cast::<MaybeUninit<OrdinaryCompletionJournal<N>>>());
            &mut *p
        }
    }
}

/// Bounded receipt for the last completed consumption. Sequences never repeat during this
/// cache lifetime, so a late confirmation cannot release a reused row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionConsumeReceipt {
    pub sequence: u64,
    pub outcome: ProcessCompletionAckOutcome,
    pub digest: [u8; 32],
}

impl<const N: usize> OrdinaryReclaimCache<N> {
    pub fn has_live_started_epoch(&self, epoch: u64) -> bool {
        self.live_started_target(epoch).is_some()
    }

    pub fn live_started_target(&self, epoch: u64) -> Option<StartTargetProcessResult> {
        if epoch == 0 { return None; }
        self.targets.iter().enumerate().find_map(|(index, target)| {
            (*target).filter(|target| target.lifecycle_epoch() == epoch
                && self.bindings[index].is_some() && self.journal.entry(index).is_none())
        })
    }

    /// Attach a policy only to the original PM-local target after its own known Started
    /// result. No later request may relabel an occupied epoch or bind to a completed parent.
    pub fn bind_started(&mut self, target: StartTargetProcessResult, launcher_epoch: u64)
        -> Result<(), KernelStatus>
    {
        let index = self.targets.iter().position(|saved| *saved == Some(target))
            .ok_or(KernelStatus::WrongState)?;
        if self.bindings[index].is_some() || self.journal.entry(index).is_some()
            || (launcher_epoch != 0 && (!self.has_live_started_epoch(launcher_epoch)
                || launcher_epoch == target.lifecycle_epoch()))
        {
            return Err(KernelStatus::WrongState);
        }
        self.bindings[index] = Some(if launcher_epoch == 0 {
            OrdinaryLifetimeBinding::AssemblyManaged
        } else {
            OrdinaryLifetimeBinding::BoundToLauncher(launcher_epoch)
        });
        Ok(())
    }

    pub fn binding(&self, epoch: u64) -> Option<OrdinaryLifetimeBinding> {
        let index = self.targets.iter().position(|target|
            target.is_some_and(|target| target.lifecycle_epoch() == epoch))?;
        self.bindings[index]
    }

    /// A request identity is data, not a capability. Select only the original PM-local
    /// coordinator saved for an exact child of this launcher.
    pub fn bound_child_stop_target(&self, launcher_epoch: u64, child_epoch: u64)
        -> Result<StartTargetProcessResult, KernelStatus>
    {
        if launcher_epoch == 0 || child_epoch == 0 { return Err(KernelStatus::InvalidDescriptor); }
        let index = self.targets.iter().position(|target|
            target.is_some_and(|target| target.lifecycle_epoch() == child_epoch))
            .ok_or(KernelStatus::StalePermit)?;
        if self.bindings[index] != Some(OrdinaryLifetimeBinding::BoundToLauncher(launcher_epoch)) {
            return Err(KernelStatus::OperationDenied);
        }
        self.targets[index].ok_or(KernelStatus::StalePermit)
    }

    /// Once the parent has a durable death fact, its live children must be stopped by PM even
    /// when the loader can no longer ask. Journal rows identify death, never a new capability.
    pub fn next_dead_launcher_child(&self) -> Option<(u64, StartTargetProcessResult)> {
        self.targets.iter().enumerate().find_map(|(index, target)| {
            let OrdinaryLifetimeBinding::BoundToLauncher(parent_epoch) = self.bindings[index]? else {
                return None;
            };
            if self.stop_issued[index] || self.journal.entry(index).is_some() {
                return None;
            }
            let parent = self.targets.iter().position(|parent|
                parent.is_some_and(|parent| parent.lifecycle_epoch() == parent_epoch))?;
            self.journal.entry(parent)?;
            Some((parent_epoch, (*target)?))
        })
    }

    /// A known D90 result (or known prior terminal state) resolves this stop attempt. The
    /// original target and binding remain until completion is durably consumed.
    pub fn mark_stop_issued(&mut self, target: StartTargetProcessResult)
        -> Result<(), KernelStatus>
    {
        let index = self.targets.iter().position(|saved| *saved == Some(target))
            .ok_or(KernelStatus::StalePermit)?;
        if !matches!(self.bindings[index], Some(OrdinaryLifetimeBinding::BoundToLauncher(_))) {
            return Err(KernelStatus::OperationDenied);
        }
        self.stop_issued[index] = true;
        Ok(())
    }

    /// Fetch only the oldest accepted row. ACK-pending rows remain visible as backpressure,
    /// rather than allowing a later row to overtake their unknown Kernel outcome.
    pub fn oldest_completion(&self, sequence: u64)
        -> Result<Option<(usize, JournalEntry, &[u8; COMPLETION_RECORD_BYTES])>, KernelStatus>
    {
        let oldest = self.journal.rows.iter().enumerate()
            .filter_map(|(index, entry)| entry.map(|entry| (index, entry)))
            .min_by_key(|(_, entry)| entry.sequence);
        let Some((index, entry)) = oldest else {
            return if sequence == 0 { Ok(None) } else { Err(KernelStatus::StalePermit) };
        };
        if sequence != 0 && sequence != entry.sequence { return Err(KernelStatus::StalePermit); }
        if entry.outcome.is_none() { return Err(KernelStatus::WouldBlock); }
        if self.targets[index].is_none() { return Err(KernelStatus::WrongState); }
        Ok(Some((index, entry, self.journal.record(index).ok_or(KernelStatus::WrongState)?)))
    }

    pub fn consumed(&self, receipt: CompletionConsumeReceipt) -> bool {
        self.last_consumed == Some(receipt)
    }

    /// The caller has already authenticated a Confirm request. Match the complete immutable
    /// receipt before selecting the original local capability; payload identities are not handles.
    pub fn prepare_consume(&self, receipt: CompletionConsumeReceipt)
        -> Result<Option<OrdinaryCompletionConsume>, KernelStatus>
    {
        if receipt.sequence == 0 { return Err(KernelStatus::InvalidDescriptor); }
        if self.consumed(receipt) { return Ok(None); }
        let (index, entry, bytes) = self.oldest_completion(receipt.sequence)?
            .ok_or(KernelStatus::StalePermit)?;
        if entry.outcome != Some(receipt.outcome) || blake3::hash(bytes).as_bytes() != &receipt.digest {
            return Err(KernelStatus::StalePermit);
        }
        let target = self.targets[index].ok_or(KernelStatus::WrongState)?;
        if self.targets.iter().enumerate().any(|(child_index, child)| {
            child.is_some()
                && self.bindings[child_index] == Some(OrdinaryLifetimeBinding::BoundToLauncher(target.lifecycle_epoch()))
                && !self.stop_issued[child_index]
                && self.journal.entry(child_index).is_none()
        }) {
            return Err(KernelStatus::WouldBlock);
        }
        let close = TrapCall::close_process_coordinator(target.process())?;
        Ok(Some(OrdinaryCompletionConsume { index, target, entry, receipt, close, finished: false, uncertain: None }))
    }
}

/// One exact typed Close. Unknown or noncanonical outcomes retain the original row, capability,
/// and call. Only known success publishes the receipt and releases both original markers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrdinaryCompletionConsume {
    index: usize,
    target: StartTargetProcessResult,
    entry: JournalEntry,
    receipt: CompletionConsumeReceipt,
    close: TrapCall,
    finished: bool,
    uncertain: Option<KernelCallError>,
}

impl OrdinaryCompletionConsume {
    pub fn progress<const N: usize>(&mut self, cache: &mut OrdinaryReclaimCache<N>,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
        -> Result<CompletionConsumeReceipt, KernelCallError>
    {
        if let Some(error) = self.uncertain { return Err(error); }
        if self.finished {
            return if cache.consumed(self.receipt) { Ok(self.receipt) }
                else { Err(KernelCallError::NonCanonicalSuccess) };
        }
        if cache.targets.get(self.index) != Some(&Some(self.target))
            || cache.journal.entry(self.index) != Some(self.entry)
            || cache.journal.record(self.index).is_none_or(|body|
                blake3::hash(body).as_bytes() != &self.receipt.digest)
        { return Err(KernelCallError::NonCanonicalSuccess); }
        if let Err(error) = execute(self.close).and_then(KernelCallSuccess::expect_empty) {
            // Close is linear: an unknown result may already have removed the original slot.
            // Reissuing it cannot recover that success and must not be treated as replay-safe.
            self.uncertain = Some(error);
            return Err(error);
        }
        cache.targets[self.index] = None;
        cache.bindings[self.index] = None;
        cache.stop_issued[self.index] = false;
        cache.journal.rows[self.index] = None;
        cache.last_consumed = Some(self.receipt);
        self.finished = true;
        Ok(self.receipt)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CompletionPhase {
    #[default]
    Projection,
    Read { exit: u64, window: Option<(u64, usize)> },
    Ack { exit: u64, generation: u32 },
    Full,
}

/// One selected cached observation and exact call. The body bank remains in the original row.
#[derive(Default)]
pub struct OrdinaryReclaimClient {
    cursor: usize,
    selected: Option<(usize, StartTargetProcessResult, Option<(u64, u64)>)>,
    pending_call: Option<TrapCall>,
    completion: CompletionPhase,
}

impl OrdinaryReclaimClient {
    pub fn cursor(&self) -> usize { self.cursor }
    pub fn selected(&self) -> Option<(usize, StartTargetProcessResult, Option<(u64, u64)>)> { self.selected }
    pub fn pending_call(&self) -> Option<TrapCall> { self.pending_call }

    pub fn holds_read_window(&self) -> bool {
        matches!(self.completion, CompletionPhase::Read { window: Some(_), .. })
    }

    pub fn custody_full(&self) -> bool { self.completion == CompletionPhase::Full }

    pub fn progress<const N: usize>(
        &mut self,
        targets: &[Option<StartTargetProcessResult>],
        journal: &mut OrdinaryCompletionJournal<N>,
        output_va: u64,
        output: &mut [u8; COMPLETION_RECORD_BYTES],
        deadline: impl FnOnce() -> Result<AbsoluteDeadline, KernelCallError>,
        execute: &mut impl FnMut(TrapCall, &mut [u8; COMPLETION_RECORD_BYTES]) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<(), KernelCallError> {
        if self.custody_full() { return Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted)); }
        if targets.len() > N { return Err(KernelCallError::NonCanonicalSuccess); }
        if self.selected.is_none() {
            if targets.is_empty() { return Ok(()); }
            self.selected = (0..targets.len()).find_map(|offset| {
                let index = (self.cursor + offset) % targets.len();
                if journal.entry(index).is_some() { return None; }
                targets[index].map(|target| (index, target, None))
            });
            if self.selected.is_none() { return Ok(()); }
        }
        let (index, target, progress) = self.selected.expect("original cached observation");
        if targets.get(index) != Some(&Some(target)) { return Err(KernelCallError::NonCanonicalSuccess); }
        if let CompletionPhase::Read { exit, window } = self.completion {
            let actual = (output_va, output.as_ptr() as usize);
            if window.is_some_and(|saved| saved != actual) {
                return Err(KernelCallError::NonCanonicalSuccess);
            }
            self.completion = CompletionPhase::Read { exit, window: Some(actual) };
        }
        let call = match self.pending_call {
            Some(call) => call,
            None => {
                let deadline = deadline()?;
                let call = match self.completion {
                    CompletionPhase::Projection => match progress {
                        Some((exit, sequence)) => TrapCall::progress_process_reclaim(target.process(), exit, sequence, deadline),
                        None => TrapCall::observe_process_reclaim(target.process(), deadline),
                    },
                    CompletionPhase::Read { exit, .. } => TrapCall::read_process_completion(target.process(), exit, output_va, deadline),
                    CompletionPhase::Ack { exit, .. } => TrapCall::acknowledge_process_completion(target.process(), exit, deadline),
                    CompletionPhase::Full => unreachable!(),
                }.map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                call
            }
        };
        let success = match execute(call, output) {
            Ok(success) => success,
            Err(error) => return self.attempt_error(error),
        };
        match self.completion {
            CompletionPhase::Read { exit, .. } => {
                // The DTO is discarded after extracting identity; the immutable canonical bytes
                // are the full journal fact. The local RawHandle is never derived from them.
                let record = decode_process_completion_record(success, exit, target.lifecycle_epoch(), output)?;
                let generation = record.identity.process.generation;
                match journal.accept(index, exit, generation, output) {
                    Ok(false) => self.completion = CompletionPhase::Ack { exit, generation },
                    Ok(true) | Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted)) => {
                        self.completion = CompletionPhase::Full;
                        self.pending_call = None;
                        return Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted));
                    }
                    Err(error) => return Err(error),
                }
                self.pending_call = None;
                Ok(())
            }
            CompletionPhase::Ack { exit, generation } => {
                let entry = journal.entry(index).ok_or(KernelCallError::NonCanonicalSuccess)?;
                if entry.exit != exit || entry.generation != generation || entry.outcome.is_some() {
                    return Err(KernelCallError::NonCanonicalSuccess);
                }
                let outcome = decode_process_completion_ack(success, generation)?;
                journal.rows[index].as_mut().expect("accepted full record").outcome = Some(outcome);
                self.rotate(index, targets.len());
                Ok(())
            }
            CompletionPhase::Projection => {
                let result = match progress {
                    Some((exit, sequence)) => ProcessReclaimResult::from_progress_success(exit, sequence, success),
                    None => ProcessReclaimResult::from_observe_success(success),
                }?;
                let observed = result.observation();
                self.pending_call = None;
                if observed.phase() == ProcessReclaimPhase::Completed {
                    self.completion = CompletionPhase::Read { exit: observed.exit(), window: None };
                } else if progress.is_none() && matches!(observed.phase(), ProcessReclaimPhase::ExitPending | ProcessReclaimPhase::Reclaiming) {
                    self.selected = Some((index, target, Some((observed.exit(), observed.sequence()))));
                } else {
                    self.rotate(index, targets.len());
                }
                Ok(())
            }
            CompletionPhase::Full => unreachable!(),
        }
    }

    fn rotate(&mut self, index: usize, length: usize) {
        self.pending_call = None;
        self.selected = None;
        self.completion = CompletionPhase::Projection;
        self.cursor = (index + 1) % length;
    }

    fn attempt_error(&mut self, error: KernelCallError) -> Result<(), KernelCallError> {
        if matches!(error, KernelCallError::Kernel(KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch)) {
            self.pending_call = None;
        }
        Err(error)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use shared::kernel_abi::{HandleType, RawHandle, ProcessReclaimBlocker, ProcessReclaimObservation};
    fn completion_record_bytes_for_test() -> [u8; shared::completion_record::COMPLETION_RECORD_BYTES] {
        use shared::completion_record::*;
        use shared::kernel_abi::HandleType;
        let process = CompletionObjectIdentity { kind: HandleType::Process, slot: 4, generation: 9 };
        let identity = CompletionExitIdentity { process, exit: 77 };
        let record = CompletionRecordObservation {
            identity,
            termination: CompletionTermination {
                identity, cause: CompletionCause::ExitDeclared, actor: CompletionActor::Kernel,
                status: 0, lifecycle_epoch: 3, address_space: Some((2, 3)), context: None,
                attachment_count: 0, attachments: [None; COMPLETION_ATTACHMENT_SLOTS],
            },
            finalized: CompletionFinalized { identity, threads_released: 1, handles_closed: 0 },
            handle_table_closure: CompletionHandleClosure {
                identity, pre_close_snapshot: [0; 32], post_close_snapshot: [0; 32], closed_handle_count: 0,
            },
            address_space_closure: CompletionAddressSpaceClosure {
                identity, lifecycle_epoch: 3, address_space: (2, 3), previous_generation: 1,
                outcome: CompletionAddressSpaceOutcome::Retired, asid: 0, root_index: 0,
                root_generation: 1, root_gpa: 0, target_harts: 0, closure_digest: [0; 32],
                initial_layout_seal_digest: [0; 32], page_set_digest: [0; 32],
                disposition_digest: [0; 32], vm_leaf_digest: [0; 32], resident_detach_digest: [0; 32],
                scrubbed_digest: [0; 32], leaf_count: 0, unique_page_count: 0, scrub_page_count: 0,
                retained_page_count: 0, remaining_attachment_count: 0, remaining_owner_count: 0,
                details: CompletionAddressSpaceDetails::Published {
                    historic_owner: (1, 1), pending_count: 0, thread_set_digest: [0; 32],
                    current_view_count: 0, current_view_digest: [0; 32], release_digest: [0; 32],
                },
            },
            ipc_closure: None, device_closure: None,
        };
        let mut bytes = [0; COMPLETION_RECORD_BYTES];
        record.encode_into(&mut bytes).unwrap();
        bytes
    }


    fn target() -> StartTargetProcessResult {
        StartTargetProcessResult::from_call_success(KernelCallSuccess {
            words: [RawHandle::new(40, 3, HandleType::Process).unwrap().raw(), 3, 0],
        }).unwrap()
    }
    fn deadline() -> AbsoluteDeadline { AbsoluteDeadline::new(500, 9) }

    #[test]
    fn bound_child_requires_exact_started_live_parent_and_retains_policy() {
        let mut storage = MaybeUninit::<OrdinaryReclaimCache<3>>::uninit();
        let cache = OrdinaryReclaimCache::initialize(&mut storage);
        let parent = target();
        let child = StartTargetProcessResult::from_call_success(KernelCallSuccess {
            words: [RawHandle::new(41, 3, HandleType::Process).unwrap().raw(), 4, 0],
        }).unwrap();
        cache.targets[0] = Some(parent);
        cache.targets[1] = Some(child);
        assert!(!cache.has_live_started_epoch(3));
        assert_eq!(cache.bind_started(child, 3), Err(KernelStatus::WrongState));
        cache.bind_started(parent, 0).unwrap();
        assert!(cache.has_live_started_epoch(3));
        assert_eq!(cache.binding(3), Some(OrdinaryLifetimeBinding::AssemblyManaged));
        assert_eq!(cache.bind_started(child, 4), Err(KernelStatus::WrongState));
        cache.bind_started(child, 3).unwrap();
        assert_eq!(cache.binding(4), Some(OrdinaryLifetimeBinding::BoundToLauncher(3)));
        assert_eq!(cache.bound_child_stop_target(3, 4), Ok(child));
        assert_eq!(cache.bound_child_stop_target(4, 3), Err(KernelStatus::OperationDenied));
        assert_eq!(cache.bound_child_stop_target(3, 3), Err(KernelStatus::OperationDenied));
        assert_eq!(cache.bound_child_stop_target(3, 0), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(cache.next_dead_launcher_child(), None);
        assert_eq!(cache.bind_started(child, 3), Err(KernelStatus::WrongState));
        cache.journal.accept(0, 77, 1, &completion_record_bytes_for_test()).unwrap();
        assert!(!cache.has_live_started_epoch(3));
        assert_eq!(cache.binding(4), Some(OrdinaryLifetimeBinding::BoundToLauncher(3)));
        assert_eq!(cache.next_dead_launcher_child(), Some((3, child)));
        cache.mark_stop_issued(child).unwrap();
        assert_eq!(cache.next_dead_launcher_child(), None);
    }
    fn select<const N: usize>(client: &mut OrdinaryReclaimClient, journal: &mut OrdinaryCompletionJournal<N>,
        output: &mut [u8; COMPLETION_RECORD_BYTES])
    {
        client.progress(&[Some(target())], journal, 0x4000, output, || Ok(deadline()), &mut |call, _| {
            assert_eq!(call, TrapCall::observe_process_reclaim(target().process(), deadline()).unwrap());
            Ok(KernelCallSuccess { words: ProcessReclaimObservation::new(ProcessReclaimPhase::Completed,
                0, ProcessReclaimBlocker::None, 77, 5).unwrap().to_result_words() })
        }).unwrap();
    }
    fn read(call: TrapCall, out: &mut [u8; COMPLETION_RECORD_BYTES]) -> Result<KernelCallSuccess, KernelCallError> {
        assert_eq!(call, TrapCall::read_process_completion(target().process(), 77, 0x4000, deadline()).unwrap());
        *out = completion_record_bytes_for_test();
        Ok(KernelCallSuccess { words: [COMPLETION_RECORD_BYTES as u64, 4, 9] })
    }

    #[test]
    fn unknown_read_retains_exact_va_and_storage_and_accepts_before_ack() {
        let mut storage = MaybeUninit::uninit();
        let journal = OrdinaryCompletionJournal::<2>::initialize(&mut storage);
        let mut client = OrdinaryReclaimClient::default();
        let mut output = [0; COMPLETION_RECORD_BYTES];
        select(&mut client, journal, &mut output);
        let unknown = KernelCallError::UnknownKernelStatus(91);
        assert_eq!(client.progress(&[Some(target())], journal, 0x4000, &mut output, || Ok(deadline()),
            &mut |c, out| { read(c, out).unwrap(); Err(unknown) }), Err(unknown));
        assert_eq!(journal.record(0), None);
        let pending = client.pending_call;
        let mut other = [0; COMPLETION_RECORD_BYTES];
        for (va, out) in [(0x4000, &mut other), (0x5000, &mut output)] {
            assert_eq!(client.progress(&[Some(target())], journal, va, out,
                || panic!("window change before Clock"), &mut |_, _| panic!("window change before invoke")),
                Err(KernelCallError::NonCanonicalSuccess));
            assert_eq!(client.pending_call, pending);
        }
        assert!(client.holds_read_window());
        assert_eq!(client.progress(&[Some(target())], journal, 0x4000, &mut output,
            || panic!("exact attempt until canonical expiry"), &mut |_, _|
                Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))),
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)));
        assert_eq!(client.pending_call, None);
        assert!(client.holds_read_window(), "canonical attempt expiry does not release Read custody to Receive");
        assert_eq!(journal.entry(0), None);
        client.progress(&[Some(target())], journal, 0x4000, &mut output, || Ok(deadline()), &mut read).unwrap();
        assert!(!client.holds_read_window());
        assert_eq!(journal.record(0), Some(&completion_record_bytes_for_test()));
        assert_eq!(journal.entry(0).unwrap().outcome, None);
        assert_eq!(journal.entry(0).unwrap().sequence, 1);
        assert_eq!(client.completion, CompletionPhase::Ack { exit: 77, generation: 9 });
    }

    #[test]
    fn last_row_is_accepted_without_ack_and_sequence_exhaustion_accepts_nothing() {
        for exhausted in [false, true] {
            let mut storage = MaybeUninit::uninit();
            let journal = OrdinaryCompletionJournal::<1>::initialize(&mut storage);
            if exhausted { journal.last_sequence = u64::MAX; }
            let mut client = OrdinaryReclaimClient::default();
            let mut output = [0; COMPLETION_RECORD_BYTES];
            select(&mut client, journal, &mut output);
            assert_eq!(client.progress(&[Some(target())], journal, 0x4000, &mut output,
                || Ok(deadline()), &mut read), Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted)));
            assert!(client.custody_full());
            assert_eq!(journal.entry(0).is_some(), !exhausted);
            if !exhausted {
                assert_eq!(journal.record(0), Some(&completion_record_bytes_for_test()));
                assert_eq!(journal.entry(0).unwrap().outcome, None);
            }
            assert_eq!(client.progress(&[Some(target())], journal, 0x4000, &mut output,
                || panic!("full custody before Clock"), &mut |_, _| panic!("no ACK or Close")),
                Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted)));
        }
    }

    #[test]
    fn history_replaced_requires_journaled_ack_pending_and_keeps_complete_old_fact() {
        let mut storage = MaybeUninit::uninit();
        let journal = OrdinaryCompletionJournal::<2>::initialize(&mut storage);
        let mut client = OrdinaryReclaimClient::default();
        let mut output = [0; COMPLETION_RECORD_BYTES];
        select(&mut client, journal, &mut output);
        client.progress(&[Some(target())], journal, 0x4000, &mut output, || Ok(deadline()), &mut read).unwrap();
        let ack = TrapCall::acknowledge_process_completion(target().process(), 77, deadline()).unwrap();
        for words in [[1, 9, 0], [1, 8, 0], [1, 10, 1], [2, 10, 0], [0, 0, 1], [1, RawHandle::GENERATION_MASK + 1, 0]] {
            assert_eq!(client.progress(&[Some(target())], journal, 0x4000, &mut output, || Ok(deadline()),
                &mut |call, _| { assert_eq!(call, ack); Ok(KernelCallSuccess { words }) }),
                Err(KernelCallError::NonCanonicalSuccess));
            assert_eq!(client.pending_call, Some(ack));
            assert_eq!(journal.entry(0).unwrap().outcome, None);
            assert_eq!(journal.record(0), Some(&completion_record_bytes_for_test()));
        }
        client.progress(&[Some(target())], journal, 0x4000, &mut output, || panic!("same exact ACK"),
            &mut |call, _| { assert_eq!(call, ack); Ok(KernelCallSuccess { words: [1, 10, 0] }) }).unwrap();
        assert_eq!(journal.entry(0).unwrap().outcome,
            Some(ProcessCompletionAckOutcome::HistoryReplaced { generation: 10 }));
        assert_ne!(journal.entry(0).unwrap().outcome, Some(ProcessCompletionAckOutcome::Acknowledged));
        assert_eq!(journal.record(0), Some(&completion_record_bytes_for_test()));
        client.progress(&[Some(target())], journal, 0x4000, &mut output, || panic!("old row retained"),
            &mut |_, _| panic!("old capability is not ACKed again or closed")).unwrap();
    }

    fn accepted_cache<const N: usize>(storage: &mut MaybeUninit<OrdinaryReclaimCache<N>>,
        outcome: Option<ProcessCompletionAckOutcome>) -> &mut OrdinaryReclaimCache<N>
    {
        let cache = OrdinaryReclaimCache::initialize(storage);
        cache.targets[0] = Some(target());
        cache.journal.accept(0, 77, 9, &completion_record_bytes_for_test()).unwrap();
        cache.journal.rows[0].as_mut().unwrap().outcome = outcome;
        cache
    }

    fn receipt(sequence: u64, outcome: ProcessCompletionAckOutcome) -> CompletionConsumeReceipt {
        CompletionConsumeReceipt { sequence, outcome,
            digest: *blake3::hash(&completion_record_bytes_for_test()).as_bytes() }
    }

    #[test]
    fn completion_fetch_and_confirm_require_oldest_complete_ack_and_exact_digest() {
        let mut storage = MaybeUninit::uninit();
        let cache = accepted_cache::<2>(&mut storage, None);
        assert_eq!(cache.oldest_completion(0), Err(KernelStatus::WouldBlock));
        cache.journal.rows[0].as_mut().unwrap().outcome = Some(ProcessCompletionAckOutcome::Acknowledged);
        assert_eq!(cache.oldest_completion(2), Err(KernelStatus::StalePermit));
        let exact = receipt(1, ProcessCompletionAckOutcome::Acknowledged);
        let mut wrong = exact;
        wrong.sequence = 0;
        assert_eq!(cache.prepare_consume(wrong), Err(KernelStatus::InvalidDescriptor));
        wrong = exact;
        wrong.digest[0] ^= 1;
        assert_eq!(cache.prepare_consume(wrong), Err(KernelStatus::StalePermit));
        wrong = exact;
        wrong.outcome = ProcessCompletionAckOutcome::HistoryReplaced { generation: 10 };
        assert_eq!(cache.prepare_consume(wrong), Err(KernelStatus::StalePermit));
        assert!(cache.prepare_consume(exact).unwrap().is_some());
        assert_eq!(cache.targets[0], Some(target()));
        assert_eq!(cache.journal.record(0), Some(&completion_record_bytes_for_test()));
    }

    #[test]
    fn completion_close_unknown_freezes_original_custody_without_reissuing_close() {
        let mut storage = MaybeUninit::uninit();
        let cache = accepted_cache::<2>(&mut storage, Some(ProcessCompletionAckOutcome::Acknowledged));
        let exact = receipt(1, ProcessCompletionAckOutcome::Acknowledged);
        let mut pending = cache.prepare_consume(exact).unwrap().unwrap();
        let error = KernelCallError::UnknownKernelStatus(91);
        assert_eq!(pending.progress(cache, &mut |call| {
            assert_eq!(call, TrapCall::close_process_coordinator(target().process()).unwrap());
            Err(error)
        }), Err(error));
        assert_eq!(pending.progress(cache, &mut |_| panic!("linear Close cannot be replayed")), Err(error));
        assert_eq!(cache.targets[0], Some(target()));
        assert_eq!(cache.journal.record(0), Some(&completion_record_bytes_for_test()));
        assert!(!cache.consumed(exact));
    }

    #[test]
    fn completion_known_close_releases_original_rows_with_bounded_late_confirmation_receipt() {
        let mut storage = MaybeUninit::uninit();
        let cache = accepted_cache::<32>(&mut storage, Some(ProcessCompletionAckOutcome::Acknowledged));
        let first = receipt(1, ProcessCompletionAckOutcome::Acknowledged);
        for sequence in 1..=65 {
            let outcome = if sequence % 2 == 0 {
                ProcessCompletionAckOutcome::HistoryReplaced { generation: 10 }
            } else { ProcessCompletionAckOutcome::Acknowledged };
            if sequence != 1 {
                cache.targets[0] = Some(target());
                cache.journal.accept(0, 77, 9, &completion_record_bytes_for_test()).unwrap();
                cache.journal.rows[0].as_mut().unwrap().outcome = Some(outcome);
            }
            let exact = receipt(sequence, outcome);
            if sequence > 2 { assert_eq!(cache.prepare_consume(first), Err(KernelStatus::StalePermit)); }
            let mut pending = cache.prepare_consume(exact).unwrap().unwrap();
            assert_eq!(pending.progress(cache, &mut |call| {
                assert_eq!(call, TrapCall::close_process_coordinator(target().process()).unwrap());
                Ok(KernelCallSuccess { words: [0; 3] })
            }), Ok(exact));
            assert_eq!(cache.targets[0], None);
            assert_eq!(cache.journal.record(0), None);
            assert!(cache.consumed(exact));
            assert_eq!(cache.prepare_consume(exact), Ok(None));
            assert_eq!(pending.progress(cache, &mut |_| panic!("known Close is never repeated")), Ok(exact));
            assert_eq!(cache.oldest_completion(0), Ok(None));
        }
        assert_eq!(cache.journal.last_sequence, 65);
    }

}
