use mm_core_audit_harness::mm_core::{CommitmentLedger, CommitmentState};
use std::panic::{catch_unwind, AssertUnwindSafe};

const PAGE: u64 = 4096;
const MAX_WHOLE_PAGES: u64 = u64::MAX & !(PAGE - 1);

fn preserve_split_overflow() {
    let mut ledger = CommitmentLedger::new(MAX_WHOLE_PAGES, MAX_WHOLE_PAGES).unwrap();
    let mut existing = ledger.reserve(MAX_WHOLE_PAGES).unwrap();
    ledger.commit_preserve(&mut existing).unwrap();
    ledger.materialize(&mut existing).unwrap();
    let mut extra = ledger.reserve(PAGE).unwrap();
    let before = (ledger.committed_bytes(), ledger.resident_bytes(), ledger.reserved_bytes());
    let observed = catch_unwind(AssertUnwindSafe(|| ledger.commit_preserve(&mut extra)));
    assert!(observed.is_err(), "current defect observation must see panic");
    assert_eq!(extra.state(), CommitmentState::VirtualReserved);
    assert_eq!((ledger.committed_bytes(), ledger.resident_bytes(), ledger.reserved_bytes()), before);
    println!("{{\"case\":\"preserve_split_sum\",\"expected\":\"Err(OverCommitted)\",\"observed\":\"panic\",\"source_state_unchanged\":true,\"ledger_unchanged\":true,\"allocated_backing_bytes\":0}}");
}

fn resident_split_overflow() {
    let mut ledger = CommitmentLedger::new(PAGE, MAX_WHOLE_PAGES).unwrap();
    let mut cache = ledger.reserve(MAX_WHOLE_PAGES).unwrap();
    ledger.commit_reloadable(&mut cache).unwrap();
    let mut preserve = ledger.reserve(PAGE).unwrap();
    ledger.commit_preserve(&mut preserve).unwrap();
    let before = (ledger.committed_bytes(), ledger.resident_bytes(), ledger.reserved_bytes());
    let observed = catch_unwind(AssertUnwindSafe(|| ledger.materialize(&mut preserve)));
    assert!(observed.is_err(), "current defect observation must see panic");
    assert_eq!(preserve.state(), CommitmentState::PreserveCommitted);
    assert_eq!((ledger.committed_bytes(), ledger.resident_bytes(), ledger.reserved_bytes()), before);
    println!("{{\"case\":\"resident_split_sum\",\"expected\":\"Err(OverCommitted)\",\"observed\":\"panic\",\"source_state_unchanged\":true,\"ledger_unchanged\":true,\"allocated_backing_bytes\":0}}");
}

fn main() {
    preserve_split_overflow();
    resident_split_overflow();
}
