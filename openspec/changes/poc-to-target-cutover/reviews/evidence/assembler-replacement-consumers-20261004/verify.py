import argparse, hashlib, json, pathlib, re, zipfile

P = pathlib.Path(__file__).resolve().parent
parser = argparse.ArgumentParser()
parser.add_argument('--current', action='store_true')
args = parser.parse_args()
sha = lambda b: hashlib.sha256(b).hexdigest()
manifest = json.loads((P / 'manifest.json').read_text())
assert {p.name for p in P.iterdir() if p.is_file()} == {'manifest.json'} | {r['path'] for r in manifest['members']}
for r in manifest['members']:
    b = (P / r['path']).read_bytes()
    assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
idx = json.loads((P / 'input-index.json').read_text())
scope = json.loads((P / 'scope.json').read_text())
pub = json.loads((P / 'publication.json').read_text())
assert len(idx['inputs']) == 23 and sum(r['kind'] == 'source' for r in idx['inputs']) == 6
assert sum(r['kind'] == 'fixture-helper' for r in idx['inputs']) == 3
assert [r['id'] for r in scope['clauses']] == [f'AR{i:02d}' for i in range(1, 21)]
assert scope['new_findings'] == 2 and scope['proposal_unchecked_tasks'] == 8
assert scope['new_repair_proposals'] == ['legacy-assembler-replacement-dependent-invalidation', 'legacy-assembler-provider-key-admission']
assert scope['wrong_current_observations'] == 4 and scope['success_controls'] == 2
for key in ['cargo_or_rv64_build_executed', 'guest_or_qemu_executed', 'actual_ipc_or_store_executed', 'login_shell_app_deps_verified', 'implementation_files_modified', 'original_task_state_modified', 'architecture_body_modified']:
    assert scope[key] is False, key
with zipfile.ZipFile(P / 'inputs.zip') as inputs, zipfile.ZipFile(P / 'checks.zip') as z:
    assert inputs.testzip() is None and z.testzip() is None
    assert len(z.namelist()) == len(set(z.namelist()))
    assert sorted(inputs.namelist()) == sorted(r['path'] for r in idx['inputs'])
    for r in idx['inputs']:
        b = inputs.read(r['path'])
        assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
    log = json.loads(z.read('commands.json'))
    assert len(log['commands']) == 13
    assert all(r['rc'] == 0 and r['before_drift'] == [] and r['after_drift'] == [] and r['guarded_input_count'] == 23 for r in log['commands'])
    counts = []
    for r in log['commands']:
        stdout = z.read('validation/' + r['stdout'])
        z.read('validation/' + r['stderr'])
        if 'test_counts' in r:
            m = re.search(rb'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;', stdout)
            assert m
            actual = dict(zip(['passed', 'failed', 'ignored', 'measured', 'filtered'], map(int, m.groups())))
            assert actual == r['test_counts']
            counts.append(actual)
    assert counts == [{'passed': 10, 'failed': 0, 'ignored': 0, 'measured': 0, 'filtered': 6}] + [{'passed': 1, 'failed': 0, 'ignored': 0, 'measured': 0, 'filtered': 15}] * 6
    assert [r['argv'][2] for r in log['commands'][10:]] == scope['new_repair_proposals'] + ['poc-to-target-cutover']
    for n, h in log['adapters'].items():
        assert sha(z.read(n)) == h, n
    original = inputs.read('openspec/changes/legacy-assembler-transitive-withdrawal/tests/host.rs')
    assert z.read('host.rs') == original + z.read('observations.rs')
    excerpts = json.loads(z.read('excerpts.json'))
    assert len(excerpts['records']) == 18 and sum(r['kind'] == 'function' for r in excerpts['records']) == 8
    for n, h in excerpts['generated'].items():
        assert sha(z.read(n)) == h, n
    targets = {'crates/sos-services/src/lib.rs': 'protocol_fixture.rs', 'crates/sos-services/src/bin/service_assembler.rs': 'assembler_fixture.rs', 'crates/sos-services/src/bin/service_ipc_reg.rs': 'registry_fixture.rs'}
    for r in excerpts['records']:
        source = inputs.read(r['source'])
        assert sha(source) == r['source_sha256']
        body = b''.join(source.splitlines(keepends=True)[r['start_line'] - 1:r['end_line']])
        assert len(body) == r['bytes'] and sha(body) == r['sha256'] and z.read(targets[r['source']]).count(body) == 1, r['name']
    for n, r in scope['artifacts'].items():
        b = z.read('artifacts/' + n)
        assert len(b) == r['bytes'] and sha(b) == r['sha256'], n
    dep = z.read('artifacts/observer.d').decode().splitlines()[0].split(': ', 1)[1].split()
    source = log['commands'][2]['argv'][3]
    parent = pathlib.PurePosixPath(source).parent
    assert source.endswith('/assembler-replacement-consumers/host.rs')
    assert dep == [source] + [str(parent / n) for n in ['protocol_fixture.rs', 'registry_fixture.rs', 'assembler_fixture.rs']]
    observations = json.loads(z.read('observations.json'))
    assert len(observations) == 6
    for row, observation in zip(log['commands'][4:10], observations):
        assert row['name'] == observation['command']
        matches = re.findall(r'AUDIT_JSON=(\{[^\n]+\})', z.read('validation/' + row['stdout']).decode())
        assert len(matches) == 1 and json.loads(matches[0]) == observation['observation']
    cases = {r['observation']['case']: r['observation'] for r in observations}
    A, B, C, D = 0x11111111, 0x22222222, 0x33333333, 0x44444444
    assert cases['replacement-key-change']['incremental']['keys'] == [B, C, D] and cases['replacement-key-change']['cold']['keys'] == [D]
    assert cases['replacement-failure']['incremental']['keys'] == [B, C] and cases['replacement-failure']['cold']['keys'] == []
    assert cases['same-key-control']['incremental'] == cases['same-key-control']['cold']
    assert cases['duplicate-withdrawal']['incremental']['keys'] == [] and cases['duplicate-withdrawal']['cold']['keys'] == [C, D]
    assert cases['duplicate-l-raise']['incremental']['keys'] == cases['duplicate-l-raise']['cold']['keys'] == []
    assert cases['unique-l-raise-control']['incremental'] == cases['unique-l-raise-control']['cold']
    assert cases['unique-l-raise-control']['incremental']['keys'] == [D]
    for case in ['replacement-key-change', 'replacement-failure']:
        rows = {r['name']: r for r in cases[case]['incremental']['entries']}
        assert all(not rows[n]['failed'] and not rows[n]['inactive'] and rows[n]['bindings'][0]['used'] for n in [B, C])
    for case, name in [('duplicate-withdrawal', B), ('duplicate-l-raise', A)]:
        row = next(r for r in cases[case]['incremental']['entries'] if r['name'] == name)
        assert row['registered'] == [True] and not row['failed'] and not row['inactive'] and row['provider_keys'] == [D]
    supplement = {r['path']: r for r in scope['supplemental_inventory_inputs']}
    assert len(supplement) == 12
    for path, r in supplement.items():
        b = z.read('supplemental-inputs/' + path)
        assert len(b) == r['bytes'] and sha(b) == r['sha256'], path
    inventory = json.loads(z.read('inventory.json'))
    assert inventory['head_stable'] and inventory['read_file_hashes_stable']
    for r in inventory['inputs']:
        b = z.read('supplemental-inputs/' + r['path']) if r['path'] in supplement else inputs.read(r['path'])
        assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
    for change, receipt in scope['status_navigation_receipts'].items():
        path = 'openspec/changes/' + change + '/tasks.md'
        b = z.read('supplemental-inputs/' + path) if path in supplement else inputs.read(path)
        assert len(re.findall(rb'^- \[[xX]\]', b, re.M)) == receipt['checked']
        assert len(re.findall(rb'^- \[ \]', b, re.M)) == receipt['unchecked']
    for path, r in pub['owned_documents'].items():
        b = z.read('owned-documents/' + path)
        assert len(b) == r['bytes'] and sha(b) == r['sha256'], path
    for change in scope['new_repair_proposals']:
        tasks = z.read('owned-documents/openspec/changes/' + change + '/tasks.md')
        assert tasks.count(b'- [ ]') == 4 and b'- [x]' not in tasks
    for path, row in pub['navigation'].items():
        before = z.read('navigation-before/' + path)
        assert sha(before) == row['working_before_sha256']
        after = before
        for rep in row['replacements']:
            assert after.count(rep['old'].encode()) == 1
            after = after.replace(rep['old'].encode(), rep['new'].encode(), 1)
        for ins in row['insertions']:
            anchor = ins['anchor'].encode()
            assert after.count(anchor) == 1
            at = after.index(anchor) + (len(anchor) if ins['after'] else 0)
            after = after[:at] + ins['text'].encode() + after[at:]
        assert sha(after) == row['working_after_sha256']

drift = []
if args.current:
    root = next(p for p in P.parents if (p / 'Cargo.toml').is_file() and (p / 'openspec').is_dir())
    for r in idx['inputs'] + scope['supplemental_inventory_inputs']:
        p = root / r['path']
        b = p.read_bytes() if p.is_file() else b''
        if r['path'] in pub['navigation']:
            row = pub['navigation'][r['path']]
            for ins in reversed(row['insertions']):
                assert b.count(ins['text'].encode()) == 1
                b = b.replace(ins['text'].encode(), b'', 1)
            for rep in reversed(row['replacements']):
                assert b.count(rep['new'].encode()) == 1
                b = b.replace(rep['new'].encode(), rep['old'].encode(), 1)
        if sha(b) != r['sha256']:
            drift.append(r['path'])
    for path, r in pub['owned_documents'].items():
        b = (root / path).read_bytes() if (root / path).is_file() else b''
        if len(b) != r['bytes'] or sha(b) != r['sha256']:
            drift.append(path)
    for path, row in pub['navigation'].items():
        if sha((root / path).read_bytes()) != row['working_after_sha256']:
            drift.append(path)
print(json.dumps({'verified': True, 'clauses': 20, 'original_host_tests': 10, 'new_host_observations': 6, 'wrong_current_observations': 4, 'new_proposals': 2, 'unchecked_tasks': 8, 'current_input_drift': sorted(set(drift)), 'limits': 'Archive bytes only; no archived code executed. Extracted host control observations, no full module/Cargo/RV64/IPC/store/guest/QEMU/formal or ordinary login/app-deps validation.'}, ensure_ascii=False))
