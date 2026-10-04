#[test]
fn changed_provider_key_invalidates_transitive_consumers_independent_of_graph_order() {
    reset();
    let old_provider = package(&[A], &[]);
    let new_provider = package(&[D], &[]);
    let consumer_b = package(&[B], &[A]);
    let consumer_c = package(&[C], &[B]);
    let before = graph(&[(A, old_provider), (B, consumer_b), (C, consumer_c)]);
    // Put the unchanged consumers before the replaced provider in the new graph.
    let after = graph(&[(C, consumer_c), (B, consumer_b), (A, new_provider)]);
    reconcile(&before);
    reconcile(&after);

    assert_eq!(registry::keys(), BTreeSet::from([D]));
    assert!(registry::lookup(A).0 == false);
    for name in [B, C] {
        let e = entry(name);
        assert!(e.inactive || e.failed, "entry {name:x} must not remain active");
        assert!(!e.reg.iter().any(|v| *v));
        assert!(!e.bind.iter().any(|b| b.used));
    }
    let replaced = entry(A);
    assert!(!replaced.inactive && !replaced.failed && replaced.reg[0]);
}

#[test]
fn failed_provider_replacement_invalidates_transitive_consumers() {
    reset();
    let old_provider = package(&[A], &[]);
    let failing_provider = package(&[D], &[E]);
    let consumer_b = package(&[B], &[A]);
    let consumer_c = package(&[C], &[B]);
    let before = graph(&[(A, old_provider), (B, consumer_b), (C, consumer_c)]);
    let after = graph(&[(A, failing_provider), (B, consumer_b), (C, consumer_c)]);
    reconcile(&before);
    reconcile(&after);

    assert!(registry::keys().is_empty());
    assert!(!registry::lookup(A).0 && !registry::lookup(D).0);
    let provider = entry(A);
    assert!(provider.failed && !provider.inactive);
    assert!(!provider.reg.iter().any(|v| *v));
    assert!(!provider.bind.iter().any(|b| b.used));
    for name in [B, C] {
        let e = entry(name);
        assert!(e.inactive || e.failed, "entry {name:x} must not remain active");
        assert!(!e.reg.iter().any(|v| *v));
        assert!(!e.bind.iter().any(|b| b.used));
    }
}

#[test]
fn same_provider_key_success_keeps_consumers_active() {
    reset();
    let old_provider = package(&[A], &[]);
    let new_provider = package(&[A], &[]);
    let consumer_b = package(&[B], &[A]);
    let consumer_c = package(&[C], &[B]);
    reconcile(&graph(&[(A, old_provider), (B, consumer_b), (C, consumer_c)]));
    reconcile(&graph(&[(A, new_provider), (B, consumer_b), (C, consumer_c)]));

    assert_eq!(registry::keys(), BTreeSet::from([A, B, C]));
    for name in [A, B, C] {
        let e = entry(name);
        assert!(!e.inactive && !e.failed);
        assert!(e.reg[0]);
    }
    assert!(entry(B).bind[0].used && entry(C).bind[0].used);
}

#[test]
fn replaced_shared_provider_invalidates_consumer_with_all_edges_cleared() {
    reset();
    let old_provider = package(&[A], &[]);
    let second_provider = package(&[B], &[]);
    let new_provider = package(&[D], &[]);
    let consumer = package(&[C], &[A, B]);
    reconcile(&graph(&[(A, old_provider), (B, second_provider), (C, consumer)]));
    assert!(entry(C).bind[0].used && entry(C).bind[1].used);
    reconcile(&graph(&[(A, new_provider), (B, second_provider), (C, consumer)]));

    assert_eq!(registry::keys(), BTreeSet::from([B, D]));
    let e = entry(C);
    assert!(e.inactive || e.failed);
    assert!(!e.reg.iter().any(|v| *v));
    assert!(!e.bind.iter().any(|b| b.used));
    assert!(entry(B).reg[0] && !entry(B).inactive);
}

#[test]
fn replaced_provider_cycle_terminates_and_preserves_unrelated_entry() {
    reset();
    let provider = package(&[A], &[]);
    let package_b = package(&[B], &[]);
    let package_c = package(&[C], &[]);
    let unrelated = package(&[E], &[]);
    let changed_provider = package(&[D], &[]);
    reconcile(&graph(&[(A, provider), (B, package_b), (C, package_c), (E, unrelated)]));
    unsafe {
        let entries = &mut *ENTRIES.0.get();
        let ia = entries.iter().position(|e| e.present && e.name == A).unwrap();
        let ib = entries.iter().position(|e| e.present && e.name == B).unwrap();
        let ic = entries.iter().position(|e| e.present && e.name == C).unwrap();
        entries[ia].bind[0] = Binding { d_key: C, kind: KIND_ASM_ENTRY, pid: ASM_PID, provider: C, used: true };
        entries[ib].bind[0] = Binding { d_key: A, kind: KIND_ASM_ENTRY, pid: ASM_PID, provider: A, used: true };
        entries[ic].bind[0] = Binding { d_key: B, kind: KIND_ASM_ENTRY, pid: ASM_PID, provider: B, used: true };
    }
    let after = graph(&[(A, changed_provider), (B, package_b), (C, package_c), (E, unrelated)]);
    reconcile(&after);

    let incremental_keys = registry::keys();
    for name in [A, B, C] {
        let e = entry(name);
        assert!(!e.bind.iter().any(|b| b.used));
        if e.inactive || e.failed {
            assert!(!e.reg.iter().any(|v| *v));
        }
    }
    assert!(!entry(E).inactive && entry(E).reg[0]);

    // B/C have no declared dependencies in this fixture, so cold assembly may
    // legitimately activate them. Compare the final provider set and ensure
    // the injected finite cycle did not leave incremental state behind.
    reset_runtime();
    reconcile(&after);
    assert_eq!(incremental_keys, registry::keys());
}
