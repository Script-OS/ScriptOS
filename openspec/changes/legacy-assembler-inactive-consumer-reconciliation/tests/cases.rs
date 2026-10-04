fn active_snapshot() -> (BTreeSet<u32>, Vec<(u32, Vec<(u32, u32)>)>) {
    let keys = registry::keys();
    let mut bindings = unsafe {
        (&*ENTRIES.0.get())
            .iter()
            .filter(|e| e.present && !e.inactive && !e.failed)
            .map(|e| {
                let used = e
                    .bind
                    .iter()
                    .filter(|b| b.used)
                    .map(|b| (b.d_key, b.provider))
                    .collect::<Vec<_>>();
                (e.name, used)
            })
            .collect::<Vec<_>>()
    };
    bindings.sort_by_key(|(name, _)| *name);
    (keys, bindings)
}

fn assert_active_chain(provider_entry: u32) {
    assert_eq!(registry::keys(), BTreeSet::from([A, B, C]));
    for name in [B, C] {
        let e = entry(name);
        assert!(!e.inactive && !e.failed, "entry {name:x} should be active");
        assert!(e.reg[0]);
        assert!(e.bind[0].used);
    }
    assert_eq!(entry(B).bind[0].provider, provider_entry);
    assert_eq!(entry(C).bind[0].provider, B);
}

fn assert_matches_cold(graph_rev: &[u8; 32], hot: (BTreeSet<u32>, Vec<(u32, Vec<(u32, u32)>)>)) {
    reset_runtime();
    reconcile(graph_rev);
    assert_eq!(hot, active_snapshot());
}

#[test]
fn removed_provider_key_handed_to_new_entry_recovers_three_level_chain() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[A]);
    let pc = package(&[C], &[B]);
    let pd = package(&[A], &[]);
    let before = graph(&[(A, pa), (B, pb), (C, pc)]);
    let after = graph(&[(D, pd), (B, pb), (C, pc)]);
    reconcile(&before);
    reconcile(&after);

    assert_active_chain(D);
    assert_matches_cold(&after, active_snapshot());
}

#[test]
fn removed_provider_key_handed_to_revised_entry_recovers_three_level_chain() {
    reset();
    let pa = package(&[A], &[]);
    let old_d = package(&[D], &[]);
    let new_d = package(&[A], &[]);
    let pb = package(&[B], &[A]);
    let pc = package(&[C], &[B]);
    let before = graph(&[(A, pa), (D, old_d), (B, pb), (C, pc)]);
    let after = graph(&[(D, new_d), (B, pb), (C, pc)]);
    reconcile(&before);
    reconcile(&after);

    assert_active_chain(D);
    assert!(entry(D).reg[0] && !entry(D).inactive && !entry(D).failed);
    assert_matches_cold(&after, active_snapshot());
}

#[test]
fn provider_returned_in_later_explicit_update_recovers_inactive_chain() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[A]);
    let pc = package(&[C], &[B]);
    let all = graph(&[(A, pa), (B, pb), (C, pc)]);
    let without_a = graph(&[(B, pb), (C, pc)]);
    reconcile(&all);
    reconcile(&without_a);
    assert!(entry(B).inactive && entry(C).inactive);
    reconcile(&all);

    assert_active_chain(A);
    assert_matches_cold(&all, active_snapshot());
}

#[test]
fn still_missing_provider_keeps_consumers_inactive_without_live_bindings() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[A]);
    let pc = package(&[C], &[B]);
    let before = graph(&[(A, pa), (B, pb), (C, pc)]);
    let after = graph(&[(B, pb), (C, pc)]);
    reconcile(&before);
    reconcile(&after);

    assert!(registry::keys().is_empty());
    for name in [B, C] {
        let e = entry(name);
        assert!(e.inactive && !e.failed);
        assert!(!e.reg.iter().any(|registered| *registered));
        assert!(!e.bind.iter().any(|binding| binding.used));
    }
    let hot = active_snapshot();
    reset_runtime();
    reconcile(&after);
    assert_eq!(hot, active_snapshot());
}

#[test]
fn failed_revision_stays_failed_after_its_dependency_is_added() {
    reset();
    let failing = package(&[B], &[A]);
    let provider = package(&[A], &[]);
    let initial = graph(&[(C, failing)]);
    reconcile(&initial);
    assert!(entry(C).failed);
    let checkouts_before = STORE.with(|v| v.borrow().2);

    let updated = graph(&[(D, provider), (C, failing)]);
    reconcile(&updated);
    assert!(entry(C).failed && !entry(C).inactive);
    assert!(!entry(C).reg.iter().any(|registered| *registered));
    assert!(!entry(C).bind.iter().any(|binding| binding.used));
    assert_eq!(registry::keys(), BTreeSet::from([A]));
    // Graph + new provider package/content only; the failed descriptor is skipped.
    assert_eq!(STORE.with(|v| v.borrow().2), checkouts_before + 3);
}

#[test]
fn shared_requirement_recovers_once_and_preserves_unrelated_provider() {
    reset();
    let pa = package(&[A], &[]);
    let pd = package(&[D], &[]);
    let pe = package(&[A], &[]);
    let pc = package(&[C], &[A, D]);
    let before = graph(&[(A, pa), (D, pd), (C, pc)]);
    let after = graph(&[(E, pe), (D, pd), (C, pc)]);
    reconcile(&before);
    reconcile(&after);

    assert_eq!(registry::keys(), BTreeSet::from([A, C, D]));
    let consumer = entry(C);
    assert!(!consumer.inactive && !consumer.failed);
    assert!(consumer.reg[0] && consumer.bind[0].used && consumer.bind[1].used);
    assert_eq!(consumer.bind[0].provider, E);
    assert_eq!(consumer.bind[1].provider, D);
    assert!(entry(D).reg[0] && !entry(D).inactive);
    let hot = active_snapshot();
    assert_matches_cold(&after, hot);
}

#[test]
fn unaffected_active_entry_is_not_reloaded_during_recovery() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[A]);
    let pu = package(&[E], &[]);
    let returned = package(&[A], &[]);
    let before = graph(&[(A, pa), (B, pb), (E, pu)]);
    let removed = graph(&[(B, pb), (E, pu)]);
    let restored = graph(&[(D, returned), (B, pb), (E, pu)]);
    reconcile(&before);
    reconcile(&removed);
    let count_before = STORE.with(|v| v.borrow().2);
    reconcile(&restored);

    assert!(entry(E).reg[0] && !entry(E).inactive && !entry(E).failed);
    assert_eq!(STORE.with(|v| v.borrow().2), count_before + 3);
    assert!(entry(B).reg[0] && entry(B).bind[0].used);
    assert_eq!(registry::keys(), BTreeSet::from([A, B, E]));
}

#[test]
fn finite_binding_cycle_is_withdrawn_and_recovery_does_not_loop() {
    reset();
    let pa = package(&[A], &[]);
    let pb = package(&[B], &[]);
    let pc = package(&[C], &[]);
    let pd = package(&[A], &[]);
    reconcile(&graph(&[(A, pa), (B, pb), (C, pc)]));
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
    }
    let after = graph(&[(D, pd), (B, pb), (C, pc)]);
    reconcile(&after);

    assert_eq!(registry::keys(), BTreeSet::from([A, B, C]));
    for name in [B, C] {
        let e = entry(name);
        assert!(!e.inactive && !e.failed);
        assert!(e.reg[0]);
    }
}
