#![allow(dead_code)]
use std::cell::{RefCell, UnsafeCell};
use std::collections::{BTreeMap, BTreeSet};
include!("protocol_fixture.rs");
use asm_protocol::*;
thread_local! {
    static STORE: RefCell<(BTreeMap<[u8;32],Vec<u8>>,u8,usize)> = RefCell::new((BTreeMap::new(),0,0));
    static LOG: RefCell<String> = const { RefCell::new(String::new()) };
}
fn putstr(s: &str) {
    LOG.with(|log| log.borrow_mut().push_str(s));
}
fn putdec(n: usize) {
    putstr(&n.to_string());
}
fn puthex(n: usize) {
    putstr(&format!("{n:x}"));
}
fn put_tag(n: u32) {
    puthex(n as usize);
}
fn quiet() -> bool {
    true
}
#[repr(align(8))]
struct Backing(UnsafeCell<[u8; GRAPH_TOTAL]>);
unsafe impl Sync for Backing {}
static BACKING: Backing = Backing(UnsafeCell::new([0; GRAPH_TOTAL]));
// Original bodies add offsets to BLOCK_VA. This adapter computes an address in owned host storage.
#[derive(Clone, Copy)]
struct OwnedBase;
const BLOCK_VA: OwnedBase = OwnedBase;
impl std::ops::Add<usize> for OwnedBase {
    type Output = usize;
    fn add(self, off: usize) -> usize {
        assert!(off < GRAPH_TOTAL);
        unsafe { (*BACKING.0.get()).as_mut_ptr().add(off) as usize }
    }
}
fn rd_u32(off: usize) -> u32 {
    assert!(off + 4 <= GRAPH_TOTAL);
    unsafe { u32::from_le_bytes(std::ptr::read_unaligned((BLOCK_VA + off) as *const [u8; 4])) }
}
fn scratch_hpa() -> usize {
    0
}
fn store_checkout(hpa: usize, revision: &[u8; 32]) -> usize {
    assert_eq!(hpa, 0);
    let bytes = STORE.with(|store| {
        let mut s = store.borrow_mut();
        s.2 += 1;
        s.0.get(revision).cloned().unwrap_or_default()
    });
    assert!(bytes.len() <= GRAPH_TOTAL);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), (*BACKING.0.get()).as_mut_ptr(), bytes.len());
    }
    bytes.len()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Error {
    Success,
    NoFreeSlot,
    NotFound,
}
struct Message {
    sender: u32,
    payload: [u8; 32],
}
mod registry {
    use super::*;
    thread_local! {static LAST:RefCell<Error>=const {RefCell::new(Error::NotFound)};}
    fn reply(_: u8, error: Error, _: usize, _: usize) {
        LAST.with(|last| *last.borrow_mut() = error);
    }
    include!("registry_fixture.rs");
    fn message(key: u32) -> Message {
        let mut m = Message {
            sender: ASM_PID as u32,
            payload: [0; 32],
        };
        m.payload[4..8].copy_from_slice(&key.to_le_bytes());
        m
    }
    pub fn register(key: u32) -> bool {
        handle_register_asm(&message(key));
        LAST.with(|v| *v.borrow() == Error::Success)
    }
    pub fn deregister(key: u32) -> bool {
        handle_dereg_asm(&message(key));
        LAST.with(|v| *v.borrow() == Error::Success)
    }
    pub fn lookup(key: u32) -> (bool, usize, u32) {
        unsafe {
            for e in &*REGS.0.get() {
                if e.used && e.name == key {
                    return (true, e.owner as usize, e.kind);
                }
            }
        }
        (false, 0, 0)
    }
    pub fn keys() -> BTreeSet<u32> {
        unsafe {
            (&*REGS.0.get())
                .iter()
                .filter(|e| e.used)
                .map(|e| e.name)
                .collect()
        }
    }
    pub fn reset() {
        unsafe {
            *REGS.0.get() = [EMPTY_ENTRY; REG_CAP];
        }
    }
}
fn reg_register_asm(key: u32) -> bool {
    registry::register(key)
}
fn reg_dereg_asm(key: u32) -> bool {
    registry::deregister(key)
}
fn reg_lookup(key: u32) -> (bool, usize, u32) {
    registry::lookup(key)
}
fn reg_bind_dep(_: u32, _: usize) -> bool {
    true
}
include!("assembler_fixture.rs");

fn reset_runtime() {
    unsafe {
        *ENTRIES.0.get() = [EMPTY_ENTRY; MAX_ENTRIES];
    }
    registry::reset();
    LOG.with(|v| v.borrow_mut().clear());
}
fn reset() {
    reset_runtime();
    STORE.with(|v| *v.borrow_mut() = (BTreeMap::new(), 0, 0));
}
fn save(bytes: Vec<u8>) -> [u8; 32] {
    STORE.with(|v| {
        let mut s = v.borrow_mut();
        s.1 += 1;
        let rev = [s.1; 32];
        s.0.insert(rev, bytes);
        rev
    })
}
fn set_u32(bytes: &mut [u8], off: usize, value: u32) {
    bytes[off..off + 4].copy_from_slice(&value.to_le_bytes());
}
fn package(provided: &[u32], required: &[u32]) -> [u8; 32] {
    assert!(provided.len() <= MAX_KEYS && required.len() <= MAX_KEYS);
    let mut content = vec![0; 64];
    set_u32(&mut content, 0, CODE_MAGIC);
    let code = save(content);
    let mut bytes = vec![0; PKG_TOTAL];
    set_u32(&mut bytes, PKG_OFF_MAGIC, PKG_MAGIC);
    set_u32(&mut bytes, PKG_OFF_D_COUNT, required.len() as u32);
    set_u32(&mut bytes, PKG_OFF_P_COUNT, provided.len() as u32);
    for (i, &key) in required.iter().enumerate() {
        set_u32(&mut bytes, PKG_OFF_D_KEYS + i * 4, key);
    }
    for (i, &key) in provided.iter().enumerate() {
        set_u32(&mut bytes, PKG_OFF_P_KEYS + i * 4, key);
    }
    bytes[PKG_OFF_CODE_REV..PKG_OFF_CODE_REV + 32].copy_from_slice(&code);
    set_u32(&mut bytes, PKG_OFF_CODE_LEN, 64);
    save(bytes)
}
fn graph(entries: &[(u32, [u8; 32])]) -> [u8; 32] {
    assert!(entries.len() <= MAX_ENTRIES);
    let mut bytes = vec![0; GRAPH_TOTAL];
    set_u32(&mut bytes, GRAPH_OFF_MAGIC, GRAPH_MAGIC);
    set_u32(&mut bytes, GRAPH_OFF_COUNT, entries.len() as u32);
    for (i, (name, rev)) in entries.iter().enumerate() {
        let off = GRAPH_OFF_ENTRIES + i * GRAPH_ENTRY_SIZE;
        set_u32(&mut bytes, off, *name);
        bytes[off + 4..off + 36].copy_from_slice(rev);
        set_u32(&mut bytes, off + 36, REALM_DEFAULT);
    }
    save(bytes)
}
fn entry(name: u32) -> Entry {
    unsafe {
        *(&*ENTRIES.0.get())
            .iter()
            .find(|e| e.present && e.name == name)
            .unwrap()
    }
}
const A: u32 = 0x11111111;
const B: u32 = 0x22222222;
const C: u32 = 0x33333333;
const D: u32 = 0x44444444;
const E: u32 = 0x55555555;
fn withdrawal_state(
    entries: &[Entry; MAX_ENTRIES],
) -> Vec<(u32, bool, bool, [bool; MAX_KEYS], [bool; MAX_KEYS])> {
    entries
        .iter()
        .map(|e| (e.name, e.present, e.inactive, e.reg, e.bind.map(|b| b.used)))
        .collect()
}

#[test]
fn three_level_withdrawal_matches_cold_active_state() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[A]);
    let pc = package(&[C], &[B]);
    let before = graph(&[(A, pa), (B, pb), (C, pc)]);
    let after = graph(&[(B, pb), (C, pc)]);
    reconcile(&before);
    reconcile(&after);
    let incremental_keys = registry::keys();
    assert!(incremental_keys.is_empty());
    for name in [B, C] {
        let e = entry(name);
        assert!(e.inactive);
        assert!(!e.reg.iter().any(|v| *v));
        assert!(!e.bind.iter().any(|b| b.used));
    }
    reset_runtime();
    reconcile(&after);
    let cold_keys = registry::keys();
    assert_eq!(incremental_keys, cold_keys);
    for name in [B, C] {
        let e = entry(name);
        assert!(!e.bind.iter().any(|b| b.used));
    }
    assert!(registry::lookup(A).0 == false);
}

#[test]
fn direct_dependent_is_withdrawn() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[A]);
    let before = graph(&[(A, pa), (B, pb)]);
    let after = graph(&[(B, pb)]);
    reconcile(&before);
    reconcile(&after);
    let b = entry(B);
    assert!(b.inactive && !b.reg[0] && !b.bind[0].used);
    assert!(registry::keys().is_empty());
}

#[test]
fn leaf_withdrawal_preserves_unrelated_entry() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[]);
    let pc = package(&[C], &[]);
    let before = graph(&[(A, pa), (B, pb), (C, pc)]);
    let after = graph(&[(A, pa), (C, pc)]);
    reconcile(&before);
    reconcile(&after);
    assert_eq!(registry::keys(), BTreeSet::from([A, C]));
    assert!(!entry(A).inactive && !entry(C).inactive);
    assert!(entry(A).reg[0] && entry(C).reg[0]);
}

#[test]
fn shared_dependency_edges_withdraw_consumer_once_and_fully() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[]);
    let pc = package(&[C], &[A, B]);
    let before = graph(&[(KEY_LIB, pa), (KEY_CLI, pb), (KEY_APP, pc)]);
    let after = graph(&[(KEY_CLI, pb), (KEY_APP, pc)]);
    reconcile(&before);
    assert!(entry(KEY_APP).bind[0].used && entry(KEY_APP).bind[1].used);
    reconcile(&after);
    let consumer = entry(KEY_APP);
    assert!(consumer.inactive && !consumer.reg[0]);
    assert!(!consumer.bind[0].used && !consumer.bind[1].used);
    assert_eq!(registry::keys(), BTreeSet::from([B]));
    assert!(entry(KEY_CLI).reg[0] && !entry(KEY_CLI).inactive);
}

#[test]
fn finite_cycle_terminates_and_repeated_withdrawal_is_idempotent() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[]);
    let pc = package(&[C], &[]);
    let all = graph(&[(A, pa), (B, pb), (C, pc)]);
    reconcile(&all);
    unsafe {
        let entries = &mut *ENTRIES.0.get();
        let ia = entries
            .iter()
            .position(|e| e.present && e.name == A)
            .unwrap();
        let ib = entries
            .iter()
            .position(|e| e.present && e.name == B)
            .unwrap();
        let ic = entries
            .iter()
            .position(|e| e.present && e.name == C)
            .unwrap();
        entries[ia].bind[0] = Binding {
            d_key: C,
            kind: KIND_ASM_ENTRY,
            pid: ASM_PID,
            provider: C,
            used: true,
        };
        entries[ib].bind[0] = Binding {
            d_key: A,
            kind: KIND_ASM_ENTRY,
            pid: ASM_PID,
            provider: A,
            used: true,
        };
        entries[ic].bind[0] = Binding {
            d_key: B,
            kind: KIND_ASM_ENTRY,
            pid: ASM_PID,
            provider: B,
            used: true,
        };
        remove_entry(entries, ia);
        let snapshot = withdrawal_state(entries);
        let log_before = LOG.with(|v| v.borrow().clone());
        remove_entry(entries, ia);
        assert_eq!(withdrawal_state(entries), snapshot);
        let log_after = LOG.with(|v| v.borrow().clone());
        let effect_lines = |log: &str| {
            log.lines()
                .filter(|line| {
                    line.contains(" stopped (dependent of ")
                        || line.contains("deregistered (inactive)")
                })
                .count()
        };
        assert_eq!(effect_lines(&log_after), effect_lines(&log_before));
    }
    assert!(registry::keys().is_empty());
    for name in [B, C] {
        let e = entry(name);
        assert!(e.inactive);
        assert!(!e.reg.iter().any(|v| *v));
        assert!(!e.bind.iter().any(|b| b.used));
    }
}

#[test]
fn replacement_provider_key_matches_cold_assembly() {
    reset();
    let old = package(&[A], &[]);
    let new = package(&[B], &[]);
    let before = graph(&[(C, old)]);
    let after = graph(&[(C, new)]);
    reconcile(&before);
    reconcile(&after);

    let incremental_keys = registry::keys();
    assert_eq!(incremental_keys, BTreeSet::from([B]));
    let replaced = entry(C);
    assert!(!replaced.inactive && !replaced.failed);
    assert_eq!(replaced.p_count, 1);
    assert_eq!(replaced.p_keys[0], B);
    assert!(replaced.reg[0]);
    assert!(!registry::lookup(A).0);

    reset_runtime();
    reconcile(&after);
    assert_eq!(incremental_keys, registry::keys());
    assert!(entry(C).reg[0]);
}

#[test]
fn failed_replacement_cleans_old_and_new_keys_and_removal_is_idempotent() {
    reset();
    let old = package(&[A], &[]);
    let bad = package(&[B], &[D]);
    let before = graph(&[(C, old)]);
    let replaced = graph(&[(C, bad)]);
    reconcile(&before);
    reconcile(&replaced);

    assert_eq!(registry::keys(), BTreeSet::new());
    let failed = entry(C);
    assert!(failed.failed && !failed.inactive);
    assert!(!failed.reg.iter().any(|v| *v));
    assert!(!failed.bind.iter().any(|b| b.used));
    assert!(!registry::lookup(A).0 && !registry::lookup(B).0);

    reconcile(&graph(&[]));
    assert!(registry::keys().is_empty());
    assert!(unsafe { (&*ENTRIES.0.get()).iter().all(|e| !e.present) });

    reset_runtime();
    reconcile(&replaced);
    assert!(entry(C).failed);
    assert!(registry::keys().is_empty());
}

#[test]
fn replacement_with_same_provider_key_has_one_registration() {
    reset();
    let old = package(&[A], &[]);
    let new = package(&[A], &[]);
    reconcile(&graph(&[(C, old)]));
    reconcile(&graph(&[(C, new)]));

    assert_eq!(registry::keys(), BTreeSet::from([A]));
    let current = entry(C);
    assert_eq!(current.p_count, 1);
    assert_eq!(current.p_keys[0], A);
    assert_eq!(current.reg.iter().filter(|v| **v).count(), 1);
    assert!(!current.failed && !current.inactive);
}

#[test]
fn failed_revision_is_not_retried_when_dependency_appears() {
    reset();
    let old = package(&[B], &[]);
    let failing = package(&[A], &[D]);
    let provider = package(&[D], &[]);
    let initial = graph(&[(C, old)]);
    reconcile(&initial);
    let failed_graph = graph(&[(C, failing)]);
    reconcile(&failed_graph);
    let failed = entry(C);
    assert!(failed.failed);
    assert!(registry::keys().is_empty());
    let failed_checkouts = STORE.with(|v| v.borrow().2);

    let with_provider = graph(&[(C, failing), (E, provider)]);
    reconcile(&with_provider);
    // One graph checkout plus the new provider package and content checkouts;
    // the same-revision failed entry itself is skipped.
    assert_eq!(STORE.with(|v| v.borrow().2), failed_checkouts + 3);
    assert!(entry(C).failed);
    assert!(!entry(C).reg.iter().any(|v| *v));
    assert!(!entry(C).bind.iter().any(|b| b.used));
    assert_eq!(registry::keys(), BTreeSet::from([D]));
}

#[test]
fn replacement_partial_dependency_resolution_clears_bindings_and_preserves_unrelated_entry() {
    reset();
    let unrelated = package(&[A], &[]);
    let old = package(&[B], &[]);
    let partial = package(&[C], &[A, D]);
    let before = graph(&[(A, unrelated), (E, old)]);
    let replaced = graph(&[(A, unrelated), (E, partial)]);
    reconcile(&before);
    assert_eq!(entry(A).bind.iter().filter(|b| b.used).count(), 0);
    reconcile(&replaced);

    let failed = entry(E);
    assert!(failed.failed && !failed.inactive);
    assert!(!failed.bind.iter().any(|b| b.used));
    assert!(!failed.reg.iter().any(|v| *v));
    assert_eq!(registry::keys(), BTreeSet::from([A]));
    assert!(entry(A).reg[0] && !entry(A).inactive);
}
