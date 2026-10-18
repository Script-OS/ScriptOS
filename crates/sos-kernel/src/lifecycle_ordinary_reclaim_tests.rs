// Included in the existing lifecycle test module to reuse its real launch fixtures.

#[test]
fn reclaim_cursor_is_physical_checked_and_does_not_validate_other_slots() {
    let mut auth = Auth::new(NoopPublication::new());
    let mut user_source = HandleTable::<4>::new();
    let mut system_source = HandleTable::<4>::new();
    let (_, user, user_permit) = prepared(&mut auth, &mut user_source);
    let (_, target, target_permit) = system_prepared(&mut auth, &mut system_source);
    let mut objects = FakeObjects::new();
    commit(&mut auth, &mut user_source, user_permit, &mut objects).unwrap();
    commit(&mut auth, &mut system_source, target_permit, &mut objects).unwrap();
    let term = auth.declare_exit(target, exit_id(), TerminationCause::ExitDeclared,
        TerminationActor::ProcessSelf, 0).unwrap();
    assert_eq!(user.slot, 0);
    assert_eq!(target.slot, 1);
    assert_eq!(auth.reclaim_termination_at(0), Ok((Some(1), None)));
    assert_eq!(auth.reclaim_termination_at(1), Ok((None, Some(&term))));
    let original = auth.processes[1];
    let ProcessSlot::ExitPending { exit, .. } = &mut auth.processes[1] else { unreachable!() };
    exit.termination.context.as_mut().unwrap().process.generation += 1;
    assert_eq!(auth.reclaim_termination_at(0), Ok((Some(1), None)));
    assert_eq!(auth.reclaim_termination_at(1), Err(KernelStatus::StalePermit));
    auth.processes[1] = original;
    for cursor in [2, usize::MAX] {
        assert_eq!(auth.reclaim_termination_at(cursor), Err(KernelStatus::InvalidDescriptor));
    }
}

#[test]
fn discovered_grant_revalidates_context_and_complete_workspace_generation_before_cache() {
    let (mut auth, mut source, caller, process, _permit, _) = ordinary_ipc_move_fixture();
    assert_eq!(auth.reclaim_termination_at(process.slot as usize).unwrap().1, None);
    auth.abort(&mut source, process, &mut FakeObjects::new()).unwrap();
    assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::StartFailed));
    assert_eq!(auth.reclaim_termination_at(process.slot as usize).unwrap().1, None);
    let term = auth.declare_exit(process, exit_id(), TerminationCause::StartFailed,
        TerminationActor::Kernel, KernelStatus::Cancelled as u64).unwrap();
    let observed = auth.acquire_discovered_reclaim_target(caller.process, &term).unwrap();
    let snapshot = auth.handles(caller.process).unwrap().snapshot_id();
    let original = auth.processes[process.slot as usize];
    let ProcessSlot::ExitPending { exit, .. } = &mut auth.processes[process.slot as usize]
        else { unreachable!() };
    exit.termination.context.as_mut().unwrap().workspace.generation += 1;
    let changed = exit.termination;
    assert_eq!(changed.context.unwrap().workspace.workspace,
        caller.context.workspace.workspace);
    assert_eq!(auth.acquire_discovered_reclaim_target(caller.process, &term),
        Err(KernelStatus::StalePermit));
    assert_eq!(auth.acquire_discovered_reclaim_target(caller.process, &changed),
        Err(KernelStatus::OperationDenied));
    assert_eq!(auth.handles(caller.process).unwrap().snapshot_id(), snapshot);
    auth.processes[process.slot as usize] = original;
    assert_eq!(auth.acquire_discovered_reclaim_target(caller.process, &term), Ok(observed));
    assert_eq!(auth.handles(caller.process).unwrap().snapshot_id(), snapshot);
}

#[test]
fn discovery_regrant_never_refreshes_the_original_closed_permit_witness() {
    let (mut auth, source, caller, process, permit, raw) = ordinary_ipc_move_fixture();
    *auth.publication.handles_mut(caller.process.slot as usize) = source;
    let first = auth.acquire_ordinary_target_process(caller.process, raw).unwrap();
    // The original component fixture owns this external table; move it out only across
    // the actual abort call, then restore it. This does not simulate production IPC.
    let mut source = core::mem::replace(auth.publication.handles_mut(
        caller.process.slot as usize), HandleTable::new());
    auth.abort(&mut source, process, &mut FakeObjects::new()).unwrap();
    *auth.publication.handles_mut(caller.process.slot as usize) = source;
    let term = auth.declare_exit(process, exit_id(), TerminationCause::StartFailed,
        TerminationActor::Kernel, KernelStatus::Cancelled as u64).unwrap();
    auth.publication.handles_mut(caller.process.slot as usize)
        .close_process_reclaim_coordinator(first.0).unwrap();
    let second = auth.acquire_discovered_reclaim_target(caller.process, &term).unwrap();
    assert_eq!(first.0.decode().unwrap().slot, second.0.decode().unwrap().slot);
    assert_eq!(first.0.decode().unwrap().generation + 1,
        second.0.decode().unwrap().generation);
    assert_eq!(auth.ordinary_target_process_observation(permit), Ok(Some(first.0)));
    assert!(auth.handles(caller.process).unwrap().occupied() < 4);
    let before = auth.handles(caller.process).unwrap().snapshot_id();
    assert_eq!(auth.acquire_ordinary_target_process(caller.process, raw),
        Err(KernelStatus::StaleHandle));
    assert_eq!(auth.handles(caller.process).unwrap().snapshot_id(), before);
    assert_eq!(auth.acquire_discovered_reclaim_target(caller.process, &term), Ok(second));
}

#[test]
fn live_process_starts_borrows_actual_committed_user_and_system_facts() {
    let mut auth = Auth::new(NoopPublication::new());
    let mut user_source = HandleTable::<4>::new();
    let mut system_source = HandleTable::<4>::new();
    let (_, user, user_permit) = prepared(&mut auth, &mut user_source);
    let (_, system, system_permit) = system_prepared(&mut auth, &mut system_source);
    assert_eq!(auth.live_process_starts().unwrap().count(), 0);
    let mut objects = FakeObjects::new();
    commit(&mut auth, &mut user_source, user_permit, &mut objects).unwrap();
    commit(&mut auth, &mut system_source, system_permit, &mut objects).unwrap();
    let expected = std::vec![auth.start_fact(user).unwrap(), auth.start_fact(system).unwrap()];
    assert_eq!(auth.live_process_starts().unwrap().copied().collect::<std::vec::Vec<_>>(), expected);
    auth.declare_exit(user, exit_id(), TerminationCause::ExitDeclared,
        TerminationActor::ProcessSelf, 0).unwrap();
    assert_eq!(auth.live_process_starts().unwrap().copied().collect::<std::vec::Vec<_>>(),
        std::vec![expected[1]]);
}

#[test]
fn live_process_starts_rejects_bad_later_slot_before_exposing_any_fact() {
    let mut auth = Auth::new(NoopPublication::new());
    let mut user_source = HandleTable::<4>::new();
    let mut system_source = HandleTable::<4>::new();
    let (_, _, user_permit) = prepared(&mut auth, &mut user_source);
    let (_, system, system_permit) = system_prepared(&mut auth, &mut system_source);
    let mut objects = FakeObjects::new();
    commit(&mut auth, &mut user_source, user_permit, &mut objects).unwrap();
    commit(&mut auth, &mut system_source, system_permit, &mut objects).unwrap();
    let slot = system.slot as usize;
    let original = auth.processes[slot];
    for case in 0..7 {
        let mut changed = original;
        let ProcessSlot::Live { generation, fact, .. } = &mut changed else { unreachable!() };
        match case {
            0 => *generation += 1,
            1 => fact.process.kind = HandleType::Thread,
            2 => fact.process.slot += 1,
            3 => fact.process.generation += 1,
            4 => fact.context.process.generation += 1,
            5 => fact.context.package_instance = PackageInstanceId::new(package() + 1).unwrap(),
            6 => *generation = 0,
            _ => unreachable!(),
        }
        auth.processes[slot] = changed;
        assert_eq!(auth.live_process_starts().err(), Some(KernelStatus::StalePermit));
        auth.processes[slot] = original;
    }
    assert_eq!(auth.live_process_starts().unwrap().count(), 2);
}

#[test]
fn dynamic_process_terminations_keep_real_user_and_system_exit_identities() {
    let mut auth = Auth::new(NoopPublication::new());
    let mut user_source = HandleTable::<4>::new();
    let mut system_source = HandleTable::<4>::new();
    let (_, user, user_permit) = prepared(&mut auth, &mut user_source);
    let (_, system, system_permit) = system_prepared(&mut auth, &mut system_source);
    assert_eq!(auth.dynamic_process_terminations().unwrap().count(), 0);
    let mut objects = FakeObjects::new();
    commit(&mut auth, &mut user_source, user_permit, &mut objects).unwrap();
    commit(&mut auth, &mut system_source, system_permit, &mut objects).unwrap();
    assert_eq!(auth.dynamic_process_terminations().unwrap().count(), 0);
    let user_exit = auth
        .declare_exit(
            user,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            17,
        )
        .unwrap();
    let system_exit = auth
        .declare_exit(
            system,
            exit_id(),
            TerminationCause::Killed,
            TerminationActor::Kernel,
            23,
        )
        .unwrap();
    assert!(matches!(
        user_exit.context.unwrap().subject,
        ExecutionSubject::User(_)
    ));
    assert!(matches!(
        system_exit.context.unwrap().subject,
        ExecutionSubject::System { .. }
    ));
    let expected = std::vec![user_exit, system_exit];
    assert_eq!(
        auth.dynamic_process_terminations()
            .unwrap()
            .collect::<std::vec::Vec<_>>(),
        expected
    );
    auth.begin_reclaim(user, user_exit.exit).unwrap();
    auth.begin_reclaim(system, system_exit.exit).unwrap();
    assert_eq!(
        auth.dynamic_process_terminations()
            .unwrap()
            .collect::<std::vec::Vec<_>>(),
        expected
    );
    assert_eq!(auth.termination_fact(user), Ok(user_exit));
    assert_eq!(auth.termination_fact(system), Ok(system_exit));
}

#[test]
fn dynamic_process_terminations_require_actual_start_failed_freeze() {
    let mut auth = Auth::new(NoopPublication::new());
    let mut source = HandleTable::<4>::new();
    let (_, process, _) = prepared(&mut auth, &mut source);
    auth.abort(&mut source, process, &mut FakeObjects::new())
        .unwrap();
    assert_eq!(
        auth.process_lifecycle(process),
        Ok(ProcessLifecycle::StartFailed)
    );
    assert_eq!(auth.dynamic_process_terminations().unwrap().count(), 0);
    let terminal = auth
        .declare_exit(
            process,
            exit_id(),
            TerminationCause::StartFailed,
            TerminationActor::Kernel,
            KernelStatus::StalePermit as u64,
        )
        .unwrap();
    assert_eq!(
        auth.dynamic_process_terminations()
            .unwrap()
            .collect::<std::vec::Vec<_>>(),
        std::vec![terminal]
    );
}

#[test]
fn dynamic_process_terminations_reject_slot_context_and_exit_drift() {
    let mut auth = Auth::new(NoopPublication::new());
    let (process, _, _, _) = live(&mut auth);
    let terminal = auth
        .declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
    let slot = process.slot as usize;
    let original = auth.processes[slot];
    for case in 0..8 {
        let mut changed = original;
        let ProcessSlot::ExitPending { generation, exit } = &mut changed else {
            unreachable!()
        };
        match case {
            0 => *generation += 1,
            1 => exit.termination.process.kind = HandleType::Thread,
            2 => exit.termination.process.slot += 1,
            3 => {
                exit.termination
                    .context
                    .as_mut()
                    .unwrap()
                    .process
                    .generation += 1
            }
            4 => exit.operation = ExitOperationId::new(terminal.exit.raw() + 1).unwrap(),
            5 => exit.termination.context = None,
            6 => exit.requires_address_space = false,
            7 => {
                let context = exit.termination.context.as_mut().unwrap();
                context.subject = system_scope().subject;
                context.package_instance = PackageInstanceId::new(package() + 1).unwrap();
            }
            _ => unreachable!(),
        }
        // Corrupt only a copy of an actual exit record; no synthetic receipt or authority.
        auth.processes[slot] = changed;
        assert_eq!(
            auth.dynamic_process_terminations().err(),
            Some(KernelStatus::StalePermit)
        );
        auth.processes[slot] = original;
    }
    assert_eq!(
        auth.dynamic_process_terminations()
            .unwrap()
            .collect::<std::vec::Vec<_>>(),
        std::vec![terminal]
    );
}

#[test]
fn bound_exit_iteration_keeps_boot_subject_for_runtime_membership_checks() {
    let mut auth = Auth::new(NoopPublication::new());
    let (process, _, _, _) = live(&mut auth);
    let terminal = auth.declare_exit(process, exit_id(), TerminationCause::ExitDeclared,
        TerminationActor::ProcessSelf, 0).unwrap();
    let slot = process.slot as usize;
    let original = auth.processes[slot];
    let mut changed = original;
    let ProcessSlot::ExitPending { exit, .. } = &mut changed else { unreachable!() };
    exit.termination.context.as_mut().unwrap().subject = ExecutionSubject::BootRoot {
        generation: BootGenerationId::new(7).unwrap(), role: RootRoleId::new(9).unwrap(),
    };
    let claimed = exit.termination;
    auth.processes[slot] = changed;
    assert_eq!(auth.bound_process_terminations().unwrap().collect::<std::vec::Vec<_>>(),
        std::vec![claimed], "Runtime must see a child claiming BootRoot and reject actual nonmembership");
    assert_eq!(auth.dynamic_process_terminations().unwrap().count(), 0);
    let ProcessSlot::ExitPending { generation, .. } = &mut auth.processes[slot] else { unreachable!() };
    *generation += 1;
    assert_eq!(auth.bound_process_terminations().err(), Some(KernelStatus::StalePermit));
    assert_eq!(auth.dynamic_process_terminations().err(), Some(KernelStatus::StalePermit),
        "BootRoot filtering cannot conceal a malformed bound slot");
    auth.processes[slot] = original;
    assert_eq!(auth.bound_process_terminations().unwrap().next(), Some(terminal));
}

#[test]
fn bound_exit_iteration_rejects_bad_later_exit_before_exposing_first() {
    let mut auth = Auth::new(NoopPublication::new());
    let mut a = HandleTable::<4>::new();
    let mut b = HandleTable::<4>::new();
    let (_, first, pa) = prepared(&mut auth, &mut a);
    let (_, second, pb) = system_prepared(&mut auth, &mut b);
    let mut objects = FakeObjects::new();
    commit(&mut auth, &mut a, pa, &mut objects).unwrap();
    commit(&mut auth, &mut b, pb, &mut objects).unwrap();
    for process in [first, second] {
        auth.declare_exit(process, exit_id(), TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf, 0).unwrap();
    }
    let slot = second.slot as usize;
    let original = auth.processes[slot];
    for missing_owner in [false, true] {
        let mut changed = original;
        let ProcessSlot::ExitPending { exit, .. } = &mut changed else { unreachable!() };
        if missing_owner {
            exit.termination.context = None;
            exit.termination.address_space = None;
            assert!(exit.requires_address_space);
        } else { exit.operation = ExitOperationId::new(exit.operation.raw() + 1).unwrap(); }
        auth.processes[slot] = changed;
        assert_eq!(auth.bound_process_terminations().err(), Some(KernelStatus::StalePermit));
        auth.processes[slot] = original;
    }
}

#[test]
fn reclaim_sequence_starts_at_zero_and_commits_only_prepared_units() {
    let mut auth = Auth::new(NoopPublication::new());
    let (process, _, _, _) = live(&mut auth);
    let exit = exit_id();
    auth.declare_exit(
        process,
        exit,
        TerminationCause::ExitDeclared,
        TerminationActor::ProcessSelf,
        0,
    )
    .unwrap();
    assert_eq!(auth.reclaim_progress_sequence(process, exit), Ok(0));

    let next = auth.prepare_reclaim_step(process, exit).unwrap();
    assert_eq!(next, 1);
    assert_eq!(auth.prepare_reclaim_step(process, exit), Ok(next));
    assert_eq!(auth.reclaim_progress_sequence(process, exit), Ok(0));
    auth.commit_reclaim_step(process, exit, next);
    assert_eq!(auth.reclaim_progress_sequence(process, exit), Ok(1));
    assert_eq!(auth.reclaim_progress_sequence(process, exit), Ok(1));
}

#[test]
fn reclaim_sequence_overflow_is_rejected_before_commit() {
    let mut auth = Auth::new(NoopPublication::new());
    let (process, _, _, _) = live(&mut auth);
    let exit = exit_id();
    auth.declare_exit(
        process,
        exit,
        TerminationCause::ExitDeclared,
        TerminationActor::ProcessSelf,
        0,
    )
    .unwrap();
    let slot = process.slot as usize;
    let ProcessSlot::ExitPending { exit: record, .. } = &mut auth.processes[slot] else {
        unreachable!();
    };
    record.completed_reclaim_steps = u64::MAX;
    let before = auth.termination_fact(process).unwrap();
    assert_eq!(
        auth.prepare_reclaim_step(process, exit),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(auth.termination_fact(process), Ok(before));
    assert_eq!(auth.reclaim_progress_sequence(process, exit), Ok(u64::MAX));
}

#[test]
fn completed_reclaim_sequence_prefers_exact_tombstone_until_replaced() {
    let mut auth = Auth::new(NoopPublication::new());
    let (process, _, _, _) = live(&mut auth);
    let start = auth.start_fact(process).unwrap();
    let exit = exit_id();
    let completion = completion_for_ack_test(&auth, process, start, exit);
    let slot = process.slot as usize;
    auth.processes[slot] = ProcessSlot::Vacant {
        next_generation: process.generation + 1,
    };
    auth.tombstones[slot] = SlotTombstone {
        generation: process.generation,
        completion: Some(completion),
        completed_reclaim_steps: 7,
        acknowledged: false,
    };
    assert_eq!(auth.reclaim_progress_sequence(process, exit), Ok(7));
    assert_eq!(
        auth.reclaim_progress_sequence(process, ExitOperationId::new(exit.raw() + 1).unwrap()),
        Err(KernelStatus::AlreadyCompleted)
    );

    auth.acknowledge_completion(process, exit).unwrap();
    let mut source = HandleTable::<4>::new();
    let (_, successor, permit) = prepared(&mut auth, &mut source);
    assert_eq!(successor.slot, process.slot);
    assert_eq!(successor.generation, process.generation + 1);
    let next_start = commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
    let next_exit = ExitOperationId::new(exit.raw() + 1).unwrap();
    let next_completion = completion_for_ack_test(&auth, successor, next_start, next_exit);
    auth.declare_exit(
        successor,
        next_exit,
        TerminationCause::ExitDeclared,
        TerminationActor::ProcessSelf,
        0,
    )
    .unwrap();
    assert_eq!(auth.reclaim_progress_sequence(process, exit), Ok(7));
    assert_eq!(auth.reclaim_progress_sequence(successor, next_exit), Ok(0));

    auth.begin_reclaim(successor, next_exit).unwrap();
    let next_slot = successor.slot as usize;
    let ProcessSlot::Reclaiming { exit: record, .. } = &mut auth.processes[next_slot] else {
        unreachable!();
    };
    record.completed_reclaim_steps = 4;
    auth.reclaim_address_space(next_start.address_space).unwrap();
    let committed = auth.commit_typed_completion_record(
        successor,
        next_exit,
        &mut FakeObjects::new(),
        next_completion.address_space_closure,
    );
    assert_eq!(committed, next_completion);
    assert_eq!(auth.reclaim_progress_sequence(successor, next_exit), Ok(5));
    assert_eq!(
        auth.reclaim_progress_sequence(process, exit),
        Err(KernelStatus::StaleHandle),
        "the bounded slot history moves to the newer exact completion"
    );
}
