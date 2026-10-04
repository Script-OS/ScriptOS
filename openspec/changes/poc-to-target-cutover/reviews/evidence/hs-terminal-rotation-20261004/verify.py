import argparse, hashlib, io, json, pathlib, re, zipfile
P = pathlib.Path(__file__).resolve().parent
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true'); args = parser.parse_args()
sha = lambda b: hashlib.sha256(b).hexdigest()
manifest = json.loads((P / 'manifest.json').read_text())
assert {p.name for p in P.iterdir() if p.is_file()} == {'manifest.json'} | {r['path'] for r in manifest['members']}
for r in manifest['members']:
    b = (P / r['path']).read_bytes(); assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
idx = json.loads((P / 'input-index.json').read_text()); scope = json.loads((P / 'scope.json').read_text()); pub = json.loads((P / 'publication.json').read_text())
assert len(idx['inputs']) == 24 and sum(r['kind'] == 'source' for r in idx['inputs']) == 14
assert [r['id'] for r in scope['clauses']] == [f'HT{i:02d}' for i in range(1, 19)]
assert scope['new_findings'] == 1 and scope['new_repair_proposals'] == ['legacy-srst-terminal-guest-reentry']
assert scope['proposal_unchecked_tasks'] == 4
assert not scope['implementation_files_modified'] and not scope['guest_csr_firmware_or_qemu_executed'] and not scope['actual_infinite_loop_proved']
assert not scope['rv64_build_executed'] and not scope['login_shell_app_deps_verified']
with zipfile.ZipFile(P / 'inputs.zip') as inputs, zipfile.ZipFile(P / 'checks.zip') as z:
    assert inputs.testzip() is None and z.testzip() is None
    assert len(z.namelist()) == len(set(z.namelist()))
    assert sorted(inputs.namelist()) == sorted(r['path'] for r in idx['inputs'])
    for r in idx['inputs']:
        b = inputs.read(r['path']); assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
    log = json.loads(z.read('commands.json'))
    assert len(log['commands']) == 11
    assert all(r['rc'] == 0 and r['before_drift'] == [] and r['after_drift'] == [] and r['guarded_input_count'] == 24 for r in log['commands'])
    counts = []
    for r in log['commands']:
        stdout = z.read('validation/' + r['stdout']); z.read('validation/' + r['stderr'])
        if 'test_counts' in r:
            m = re.search(rb'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;', stdout); assert m
            actual = dict(zip(['passed', 'failed', 'ignored', 'measured', 'filtered'], map(int, m.groups())))
            assert actual == r['test_counts']; counts.append(actual)
    assert counts == [{'passed': 10, 'failed': 0, 'ignored': 0, 'measured': 0, 'filtered': 6}] + [{'passed': 1, 'failed': 0, 'ignored': 0, 'measured': 0, 'filtered': 15}] * 6
    for n, h in log['adapters'].items(): assert sha(z.read(n)) == h, n
    excerpts = json.loads(z.read('excerpts.json')); assert len(excerpts) == 5
    fixture = z.read('fixture.rs')
    for r in excerpts:
        body = b''.join(inputs.read(r['source']).splitlines(keepends=True)[r['start_line'] - 1:r['end_line']])
        assert len(body) == r['bytes'] and sha(body) == r['sha256'] and fixture.count(body) == 1, r['marker']
    assert b'#[path = "' in fixture and b'/crates/hivebase/src/sched.rs"]' in fixture
    for n, r in scope['artifacts'].items():
        b = z.read('artifacts/' + n); assert len(b) == r['bytes'] and sha(b) == r['sha256'], n
    dep = z.read('artifacts/observer.d').decode()
    first = dep.splitlines()[0].split(': ', 1)[1].split()
    # Use the original compiler argv source position, not the generated binary.
    source = log['commands'][1]['argv'][4]
    assert source.endswith('/hs-terminal/fixture.rs')
    root = pathlib.PurePosixPath(source).parents[3]
    assert first == [source, str(root / 'crates/hivebase/src/sched.rs')]
    failed = json.loads(z.read('preparation-failure.json'))
    assert failed['actual_exit_code'] == 1 and not failed['original_command_timestamps_collected'] and not failed['product_files_modified']
    assert sha(z.read('prepare-preliminary.py')) == failed['original_adapter_sha256']
    with zipfile.ZipFile(io.BytesIO(z.read('inputs-preliminary.zip'))) as preliminary:
        assert preliminary.testzip() is None and len(preliminary.namelist()) == 2
        for name in preliminary.namelist(): assert preliminary.read(name) == inputs.read(name)
    repair = json.loads(z.read('verification-repair.json'))
    assert repair['rc'] == 1 and not repair['tests_rerun'] and not repair['product_test_artifacts_changed']
    assert sha(z.read(repair['adapter_archive'])) == repair['adapter_sha256']
    traces = json.loads(z.read('traces.json')); assert len(traces) == 6
    for row, trace in zip(log['commands'][3:9], traces):
        assert row['name'] == trace['command']
        stdout = z.read('validation/' + row['stdout']).decode()
        m = re.search(r'observed=Trace \{ entries: \[(.*?)\], resets: (\d+), stops: (\d+), timers: \[(.*?)\] \}', stdout); assert m
        entries = [{'handle': int(h), 'state': state} for h, state in re.findall(r'\((\d+), (Running \{ hart: \d+ \}|Ready|Dead|Done)\)', m.group(1))]
        assert trace['entries'] == entries and trace['reset_adapter_calls'] == int(m.group(2)) and trace['stop_adapter_calls'] == int(m.group(3))
        assert trace['timer_adapter_calls'] == [int(x) for x in m.group(4).split(', ') if x]
    assert traces[0]['entries'] == [{'handle': 0, 'state': 'Running { hart: 0 }'}, {'handle': 2, 'state': 'Running { hart: 0 }'}, {'handle': 2, 'state': 'Done'}]
    assert traces[0]['reset_adapter_calls'] == 0
    assert traces[1]['entries'][-1] == {'handle': 1, 'state': 'Running { hart: 0 }'}
    assert [r['reset_adapter_calls'] for r in traces] == [0, 0, 1, 1, 0, 1]
    assert len(traces[-1]['entries']) == 6 and traces[-1]['timer_adapter_calls'] == [100] * 5
    supplement = {r['path']: r for r in scope['supplemental_inventory_inputs']}
    for path, r in supplement.items():
        b = z.read('supplemental-inputs/' + path); assert len(b) == r['bytes'] and sha(b) == r['sha256']
        if path.endswith('/tasks.md'):
            counts = {'checked': len(re.findall(rb'^- \[[xX]\]', b, re.M)), 'unchecked': len(re.findall(rb'^- \[ \]', b, re.M))}
            assert counts == scope['status_navigation_receipts'][path.split('/')[2]]
    inventory = json.loads(z.read('luna/hs-terminal-inventory/inventory.json'))
    assert inventory['head_stable'] and inventory['input_hashes_stable']
    for r in inventory['inputs']:
        b = z.read('supplemental-inputs/' + r['path']) if r['path'] in supplement else inputs.read(r['path'])
        assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
    for path, r in pub['owned_documents'].items():
        b = z.read('owned-documents/' + path); assert len(b) == r['bytes'] and sha(b) == r['sha256']
    assert z.read('owned-documents/openspec/changes/legacy-srst-terminal-guest-reentry/tasks.md').count(b'- [ ]') == 4
    for path, row in pub['navigation'].items():
        before = z.read('navigation-before/' + path); assert sha(before) == row['working_before_sha256']; after = before
        for rep in row['replacements']:
            assert after.count(rep['old'].encode()) == 1; after = after.replace(rep['old'].encode(), rep['new'].encode(), 1)
        for ins in row['insertions']:
            anchor = ins['anchor'].encode(); assert after.count(anchor) == 1
            at = after.index(anchor) + (len(anchor) if ins['after'] else 0); after = after[:at] + ins['text'].encode() + after[at:]
        assert sha(after) == row['working_after_sha256']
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
    for path, r in pub['owned_documents'].items():
        b = (root / path).read_bytes() if (root / path).is_file() else b''
        if len(b) != r['bytes'] or sha(b) != r['sha256']: drift.append(path)
    for path, row in pub['navigation'].items():
        if sha((root / path).read_bytes()) != row['working_after_sha256']: drift.append(path)
print(json.dumps({'verified': True, 'clauses': 18, 'original_scheduler_tests': 10, 'host_control_observations': 6, 'new_proposals': 1, 'current_input_drift': sorted(set(drift)), 'limits': 'Archive bytes only; no archived code executed. Wrong-current host observation confirms caller request, not guest/CSR/reset/hang or formal/M1 validation.'}, ensure_ascii=False))
