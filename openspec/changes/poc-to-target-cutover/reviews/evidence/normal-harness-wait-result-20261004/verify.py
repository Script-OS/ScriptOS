import argparse, ast, hashlib, json, pathlib, re, zipfile

P = pathlib.Path(__file__).resolve().parent
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true'); args = parser.parse_args()
sha = lambda b: hashlib.sha256(b).hexdigest()
manifest = json.loads((P / 'manifest.json').read_text())
assert {p.name for p in P.iterdir() if p.is_file()} == {'manifest.json'} | {r['path'] for r in manifest['members']}
for r in manifest['members']:
    b = (P / r['path']).read_bytes(); assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
idx = json.loads((P / 'input-index.json').read_text()); scope = json.loads((P / 'scope.json').read_text()); pub = json.loads((P / 'publication.json').read_text())
assert len(idx['inputs']) == 13 and sum(r['kind'] == 'source' for r in idx['inputs']) == 4
assert all(r['equals_head'] for r in idx['inputs'])
assert [r['id'] for r in scope['clauses']] == [f'HW{i:02d}' for i in range(1, 21)]
assert scope['new_findings'] == 1 and scope['unchecked_tasks'] == 4
assert scope['new_proposals'] == ['legacy-harness-wait-terminal-disambiguation']
for key in ['full_run_script_executed', 'guest_qemu_or_rust_build_executed', 'actual_pid_reuse_or_foreign_kill_proved', 'product_or_original_tasks_or_architecture_modified', 'cargo_cache_created']:
    assert scope[key] is False, key
with zipfile.ZipFile(P / 'inputs.zip') as inputs, zipfile.ZipFile(P / 'checks.zip') as z:
    assert inputs.testzip() is None and z.testzip() is None and len(z.namelist()) == len(set(z.namelist()))
    assert sorted(inputs.namelist()) == sorted(r['path'] for r in idx['inputs'])
    for r in idx['inputs']:
        b = inputs.read(r['path']); assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
    log = json.loads(z.read('commands.json'))
    assert len(log['commands']) == scope['cli_checks'] == 5
    assert sha(z.read('probe.py')) == log['adapter_sha256']
    for r in log['commands']:
        assert r['rc'] == 0 and r['before_drift'] == [] and r['after_drift'] == []
        z.read('validation/' + r['name'] + '.stdout'); z.read('validation/' + r['name'] + '.stderr')
    output = z.read('validation/03-original-eight-tests.stderr')
    assert re.search(rb'Ran 8 tests in [\d.]+s\s+OK', output) and len(re.findall(rb'^test_.*? \.\.\. ok$', output, re.M)) == 8
    test_path = 'openspec/changes/legacy-normal-harness-process-ownership/tests/test_process_ownership.py'
    text = inputs.read(test_path).decode(); tree = ast.parse(text)
    tests = [n for n in ast.walk(tree) if isinstance(n, ast.FunctionDef) and n.name.startswith('test_')]
    assert len(tests) == 8 and sum('fixture.run_wrapper(' in ast.get_source_segment(text, n) for n in tests) == 7
    excerpts = json.loads(z.read('excerpts.json')); assert len(excerpts) == 3
    runner = z.read('runner-observer.sh')
    at = runner.index(b'QEMU_STATUS=$?\n') + len(b'QEMU_STATUS=$?\n')
    gate_lines = runner[at:].splitlines(keepends=True)[:3]
    gate = b''.join(gate_lines)
    assert b'child.pid' in gate_lines[0] and b'wait-returned' in gate_lines[1] and b'while [ ! -f "$AUDIT_DIR/release" ]; do :; done' in gate_lines[2]
    ungated = runner[:at] + runner[at + len(gate):]
    for r in excerpts:
        body = b''.join(inputs.read(r['source']).splitlines(keepends=True)[r['start_line'] - 1:r['end_line']])
        assert len(body) == r['bytes'] and sha(body) == r['sha256'] and ungated.count(body) == 1, r['name']
    original_wrapper = inputs.read('crates/boot/normal_retry.sh')
    observer = z.read('wrapper-observer.sh')
    condition = b'  if [ "$TIMED_OUT" -eq 1 ] && [ "$RC" -eq "$USR1_WAIT_STATUS" ]; then\n    stop_owned_child "$RUN_PID"\n    RC=124\n  fi\n'
    assert original_wrapper.count(condition) == observer.count(condition) == 1
    observations = json.loads(z.read('observations.json')); assert len(observations) == scope['host_observations'] == 6
    assert all(r['before_drift'] == [] and r['after_drift'] == [] for r in observations)
    first = observations[0]
    assert first['first_child_confirmed_reaped_before_release'] and first['kill_requests_for_reaped_child'] == 1
    assert first['actual_first_child_exit'] == 158 and first['attempt_1_reported_status'] == 124 and first['wrapper_returncode'] == 0
    assert first['signal_to_reaped_pid_suppressed_by_adapter']
    wout = z.read('validation/04-wrapper-late-signal.stdout')
    assert b'FAILED attempt=1 rc=124' in wout and b'SUCCESS attempt=2' in wout
    assert [r['reported_status'] for r in observations[1:]] == [124, 0, 158, 7, 124]
    assert [len(r['kill_requests']) for r in observations[1:]] == [2, 0, 0, 0, 2]
    assert [r['child_live_at_signal'] for r in observations[1:]] == [False, False, False, False, True]
    for number, r in enumerate(observations[1:], 5):
        assert r['observer_returncode'] == 0
        stdout = z.read('validation/' + f'{number:02d}-' + r['case'] + '.stdout')
        assert stdout == f"QEMU_STATUS={r['reported_status']}\n".encode()
        z.read('validation/' + f'{number:02d}-' + r['case'] + '.stderr')
    supplement = {r['path']: r for r in scope['supplemental_inventory_inputs']}; assert len(supplement) == 10
    for p, r in supplement.items():
        b = z.read('supplemental-inputs/' + p); assert len(b) == r['bytes'] and sha(b) == r['sha256'], p
    inventory = json.loads(z.read('inventory.json'))
    assert inventory['head_stable'] and inventory['file_hashes_stable']
    for p, r in inventory['files'].items():
        b = z.read('supplemental-inputs/' + p) if p in supplement else inputs.read(p)
        assert len(b) == r['bytes'] and sha(b) == r['sha256'], p
    for c, r in (scope['completed_receipts'] | scope['partial_receipt']).items():
        p = 'openspec/changes/' + c + '/tasks.md'
        b = z.read('supplemental-inputs/' + p) if p in supplement else inputs.read(p)
        assert len(re.findall(rb'^- \[[xX]\]', b, re.M)) == r['checked']
        assert len(re.findall(rb'^- \[ \]', b, re.M)) == r['unchecked']
    for p, r in pub['owned_documents'].items():
        b = z.read('owned-documents/' + p); assert len(b) == r['bytes'] and sha(b) == r['sha256'], p
    tasks = z.read('owned-documents/openspec/changes/legacy-harness-wait-terminal-disambiguation/tasks.md')
    assert tasks.count(b'- [ ]') == 4 and b'- [x]' not in tasks
    for p, r in pub['navigation'].items():
        b = z.read('navigation-before/' + p); assert sha(b) == r['working_before_sha256']
        for rep in r['replacements']:
            assert b.count(rep['old'].encode()) == 1; b = b.replace(rep['old'].encode(), rep['new'].encode(), 1)
        for ins in r['insertions']:
            anchor = ins['anchor'].encode(); assert b.count(anchor) == 1
            at = b.index(anchor) + (len(anchor) if ins['after'] else 0); b = b[:at] + ins['text'].encode() + b[at:]
        assert sha(b) == r['working_after_sha256']
drift = []
if args.current:
    root = next(p for p in P.parents if (p / 'Cargo.toml').is_file() and (p / 'openspec').is_dir())
    for r in idx['inputs'] + scope['supplemental_inventory_inputs']:
        p = root / r['path']; b = p.read_bytes() if p.is_file() else b''
        if r['path'] in pub['navigation']:
            row = pub['navigation'][r['path']]
            for ins in reversed(row['insertions']): b = b.replace(ins['text'].encode(), b'', 1)
            for rep in reversed(row['replacements']): b = b.replace(rep['new'].encode(), rep['old'].encode(), 1)
        if sha(b) != r['sha256']: drift.append(r['path'])
    for p, r in pub['owned_documents'].items():
        b = (root / p).read_bytes() if (root / p).is_file() else b''
        if len(b) != r['bytes'] or sha(b) != r['sha256']: drift.append(p)
    for p, r in pub['navigation'].items():
        if sha((root / p).read_bytes()) != r['working_after_sha256']: drift.append(p)
print(json.dumps({'verified': True, 'clauses': 20, 'original_tests': 8, 'dynamic_wrapper_tests': 7, 'source_string_test': 1, 'host_observations': 6, 'cli_checks': 5, 'new_proposals': 1, 'unchecked_tasks': 4, 'current_input_drift': sorted(set(drift)), 'limits': 'Byte verification only; no archived code executed. Completed alias-status observations record and suppress signals to reaped PID. No full run.sh, guest/QEMU, actual PID reuse/foreign kill, Rust build or M1 validation.'}, ensure_ascii=False))
