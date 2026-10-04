#[test]
fn cold_graph_rejects_cross_entry_provider_collision_before_effects() {
    reset();
    let first = package(&[A], &[]);
    let second = package(&[A], &[]);
    reconcile(&graph(&[(A, first), (B, second)]));
    assert!(registry::keys().is_empty());
    assert!(unsafe { (&*ENTRIES.0.get()).iter().all(|e| !e.present) });
    LOG.with(|log| assert!(log.borrow().contains("REJECT (duplicate provider key)")));
}

#[test]
fn collision_with_live_provider_keeps_old_graph_and_registration() {
    reset();
    let old = package(&[A], &[]);
    reconcile(&graph(&[(A, old)]));
    let conflicting = package(&[A], &[E]);
    reconcile(&graph(&[(A, old), (B, conflicting)]));
    assert_eq!(registry::keys(), BTreeSet::from([A]));
    assert!(entry(A).reg[0]);
    assert!(unsafe { (&*ENTRIES.0.get()).iter().all(|e| !e.present || e.name == A) });
}

#[test]
fn duplicate_keys_within_one_package_are_rejected() {
    reset();
    let duplicate = package(&[A, A], &[]);
    reconcile(&graph(&[(A, duplicate)]));
    assert!(registry::keys().is_empty());
    assert!(unsafe { (&*ENTRIES.0.get()).iter().all(|e| !e.present) });
}

#[test]
fn duplicate_entry_names_are_rejected_before_effects() {
    reset();
    let first = package(&[A], &[]);
    let second = package(&[B], &[]);
    reconcile(&graph(&[(A, first), (A, second)]));
    assert!(registry::keys().is_empty());
    assert!(unsafe { (&*ENTRIES.0.get()).iter().all(|e| !e.present) });
}

#[test]
fn bad_package_preflight_preserves_old_provider() {
    reset();
    let old = package(&[A], &[]);
    reconcile(&graph(&[(A, old)]));
    let missing = [255; 32];
    reconcile(&graph(&[(B, missing)]));
    assert_eq!(registry::keys(), BTreeSet::from([A]));
    assert!(entry(A).reg[0]);
    assert!(unsafe { (&*ENTRIES.0.get()).iter().all(|e| !e.present || e.name == A) });
}

#[test]
fn unreachable_content_preflight_preserves_old_provider() {
    reset();
    let old = package(&[A], &[]);
    reconcile(&graph(&[(A, old)]));
    let candidate = package(&[B], &[]);
    let mut descriptor = STORE.with(|store| store.borrow().0.get(&candidate).unwrap().clone());
    descriptor[PKG_OFF_CODE_REV..PKG_OFF_CODE_REV + 32].fill(254);
    let broken = save(descriptor);
    reconcile(&graph(&[(B, broken)]));
    assert_eq!(registry::keys(), BTreeSet::from([A]));
    assert!(entry(A).reg[0]);
}

#[test]
fn full_bounded_unique_graph_is_accepted() {
    reset();
    let a = package(&[A], &[]);
    let b = package(&[B], &[]);
    let c = package(&[C], &[]);
    let d = package(&[D], &[]);
    reconcile(&graph(&[(A, a), (B, b), (C, c), (D, d)]));
    assert_eq!(registry::keys(), BTreeSet::from([A, B, C, D]));
}
