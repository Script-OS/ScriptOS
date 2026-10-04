#!/usr/bin/env python3
"""Read frozen evidence without executing archived code or binaries."""
import argparse, hashlib, json, pathlib, re, zipfile
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[5]
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true')
args = parser.parse_args()
def sha(data): return hashlib.sha256(data).hexdigest()
def read(name): return json.loads((HERE / name).read_text())
manifest = read('manifest.json')
assert {p.name for p in HERE.iterdir() if p.is_file()} == {r['path'] for r in manifest['members']} | {'manifest.json'}
for row in manifest['members']:
    data = (HERE / row['path']).read_bytes()
    assert len(data) == row['bytes'] and sha(data) == row['sha256'], row['path']
index = read('input-index.json'); scope = read('scope.json'); pub = read('publication.json')
assert len(index['inputs']) == 59
assert sum(r['kind'] == 'source' for r in index['inputs']) == 44
assert all(r['equals_head'] for r in index['inputs'] if r['kind'] == 'source')
assert sum(not r['tracked'] for r in index['inputs']) == 5
assert sum(r['tracked'] and not r['equals_head'] for r in index['inputs']) == 2
with zipfile.ZipFile(HERE / 'inputs.zip') as z:
    assert len(z.namelist()) == len(set(z.namelist())) == 59
    assert set(z.namelist()) == {r['path'] for r in index['inputs']}
    for row in index['inputs']:
        data = z.read(row['path'])
        assert len(data) == row['bytes'] and sha(data) == row['sha256'], row['path']
    tasks = z.read('openspec/changes/legacy-scheduler-idle-watchdog-eligibility/tasks.md').decode()
    assert len(re.findall(r'^- \[ \]', tasks, re.M)) == 5 and not re.search(r'^- \[[xX]\]', tasks, re.M)
    sched = z.read('crates/hivebase/src/sched.rs').decode()
    assert 'fn apply_starve' in sched and 'pub fn rotate_to_next' in sched
with zipfile.ZipFile(HERE / 'checks.zip') as z:
    assert len(z.namelist()) == len(set(z.namelist())) and z.testzip() is None
    assert not any(n.endswith('.der') for n in z.namelist())
    for name, row in scope['artifacts'].items():
        data = z.read(name)
        assert len(data) == row['bytes'] and sha(data) == row['sha256'], name
    adapter = z.read('observe.rs')
    for name in ['sched', 'rpc']:
        assert ('#[path = "' + str(ROOT / ('crates/hivebase/src/' + name + '.rs')) + '"]').encode() in adapter
    commands = json.loads(z.read('commands.json'))
    rows = commands['commands']
    assert len(rows) == scope['command_count'] == 11
    for row in rows:
        assert row['rc'] == 0 and row['before_drift'] == row['after_drift'] == []
        assert row.get('observer_sha256', sha(adapter)) == sha(adapter)
        assert 'validation/' + row['stdout'] in z.namelist() and 'validation/' + row['stderr'] in z.namelist()
    assert rows[0]['argv'][1:] == ['-vV'] and '--test' in rows[1]['argv']
    original = rows[2]
    assert original['argv'][1:] == ['sched::tests::', '--test-threads=1', '--nocapture']
    assert original['test_counts'] == {'passed': 10, 'failed': 0, 'ignored': 0, 'measured': 0, 'filtered': 6}
    original_stdout = z.read('validation/' + original['stdout']).decode()
    names = re.findall(r'^test (sched::tests::\S+) \.\.\. ok$', original_stdout, re.M)
    inventory = json.loads(z.read('luna/inventory.json'))
    assert len(names) == 10 and sorted(names) == sorted(inventory['original_test_name_crosscheck']['physical_declarations'])
    assert inventory['original_test_name_crosscheck']['exact_same_once']
    assert inventory['head_stable'] and inventory['source_hashes_stable']
    assert all(r['matches'] for r in inventory['source_vs_frozen_input_index'])
    input_rows = {r['path']: r for r in index['inputs']}
    for path, row in inventory['source_hashes_before'].items():
        assert row == inventory['source_hashes_after'][path]
        assert row['sha256'] == input_rows[path]['sha256']
    assert inventory['observer_adapter_before'] == inventory['observer_adapter_after']
    assert inventory['observer_adapter_after']['sha256'] == sha(adapter)
    assert inventory['commands_file_after']['sha256'] == sha(z.read('commands.json'))
    for row in rows[3:9]:
        assert '--exact' in row['argv'] and row['argv'][1].startswith('observations::')
        assert row['test_counts'] == {'passed': 1, 'failed': 0, 'ignored': 0, 'measured': 0, 'filtered': 15}
        output = z.read('validation/' + row['stdout']).decode()
        assert 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 15 filtered out;' in output
    defect = z.read('validation/' + rows[3]['stdout']).decode()
    assert 'idle_first_forced=Some(64) state=Running { hart: 0 } idle=true deadline=18446744073709551615 skip=0' in defect
    for row, change in zip(rows[9:], ['legacy-scheduler-idle-watchdog-eligibility', 'poc-to-target-cutover']):
        assert row['argv'][1:] == ['validate', change, '--strict']
    for key, expected in [('compilations', 1), ('original_module_tests', 10), ('new_observations', 6), ('cargo_runs', 0), ('qemu_runs', 0)]:
        assert commands[key] == scope[key] == expected
    assert all(n in z.namelist() for n in ['observe.d', 'atlas.json', 'luna/inventory.md', 'locator/inventory.json', 'locator/inventory.md'])
assert [r['id'] for r in scope['clauses']] == [f'HR{i:02d}' for i in range(1, 23)]
assert scope['new_findings'] == 1 and scope['new_repair_proposals'] == ['legacy-scheduler-idle-watchdog-eligibility']
assert scope['unchecked_repair_tasks'] == 5 and scope['strict_commands'] == 2
assert scope['host_mock_neighbors'] and not scope['full_hivebase_crate_compiled'] and not scope['hardware_execution']
assert not scope['product_files_modified'] and not scope['original_tasks_specs_architecture_modified']
assert scope['whole_os_goal_remains_active']
assert len(pub['owned_documents']) == 5 and len(pub['navigation']) == 2
assert not pub['implementation_files_modified'] and not pub['original_tasks_specs_architecture_modified']
for path, row in pub['owned_documents'].items():
    data = (ROOT / path).read_bytes()
    assert len(data) == row['bytes'] and sha(data) == row['sha256'], path
    if path.endswith('20261004-hs-rotation-rpc.md'):
        clauses = []
        for line in data.decode().splitlines():
            match = re.match(r'\| (HR\d\d) \| (.+) \| (.+) \|$', line)
            if match: clauses.append(dict(zip(['id', 'contract', 'judgment'], match.groups())))
        assert clauses == scope['clauses']
current = {}
if args.current:
    drift = []; source_drift = []
    for row in index['inputs']:
        p = ROOT / row['path']; data = p.read_bytes() if p.is_file() else b''
        if row['path'] in pub['navigation']:
            for insertion in pub['navigation'][row['path']]['insertions']:
                exact = insertion['text'].encode(); assert data.count(exact) == 1
                data = data.replace(exact, b'', 1)
        if sha(data) != row['sha256']:
            drift.append(row['path'])
            if row['kind'] == 'source': source_drift.append(row['path'])
    current = {'input_drift': drift, 'source_drift': source_drift,
        'limits': 'Byte comparison only; this is not a new test or boot result.'}
print(json.dumps({'frozen_evidence': 'PASS', 'inputs': 59, 'source_inputs': 44, 'clauses': 22,
    'original_module_tests': 10, 'new_host_observations': 6, 'strict_commands': 2, 'qemu_runs': 0,
    'new_findings': 1, 'unchecked_repair_tasks': 5, 'current': current}, ensure_ascii=False, indent=2))
