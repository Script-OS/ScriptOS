#!/usr/bin/env python3
"""Read-only verification of archives; never execute their code or binaries."""
import argparse, datetime, hashlib, json, pathlib, re, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[5]
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true'); args = parser.parse_args()
def sha(data): return hashlib.sha256(data).hexdigest()
def read(n): return json.loads((HERE / n).read_text())
def unchecked(data): return len(re.findall(r'^- \[ \]', data.decode(), re.M))
def checked(data): return len(re.findall(r'^- \[[xX]\]', data.decode(), re.M))
manifest = read('manifest.json')
assert len(manifest['members']) == 6
assert {p.name for p in HERE.iterdir() if p.is_file()} == {r['path'] for r in manifest['members']} | {'manifest.json'}
for row in manifest['members']:
    data = (HERE / row['path']).read_bytes()
    assert len(data) == row['bytes'] and sha(data) == row['sha256'], row['path']
index = read('input-index.json'); scope = read('scope.json'); pub = read('publication.json')
assert len(index['inputs']) == 26 and sum(r['kind'] == 'source' for r in index['inputs']) == 12
assert all(r['equals_head'] for r in index['inputs'] if r['kind'] == 'source')
assert sum(not r['tracked'] for r in index['inputs']) == 4
assert sum(r['tracked'] and not r['equals_head'] for r in index['inputs']) == 4
changes = ['legacy-guest-create-backing-initialization', 'legacy-guest-lifecycle-contract-reconciliation']
core = {}
with zipfile.ZipFile(HERE / 'inputs.zip') as z:
    assert len(z.namelist()) == len(set(z.namelist())) == 26 and z.testzip() is None
    assert set(z.namelist()) == {r['path'] for r in index['inputs']}
    for row in index['inputs']:
        data = z.read(row['path']); assert len(data) == row['bytes'] and sha(data) == row['sha256'], row['path']
        core[row['path']] = data
assert unchecked(core['openspec/changes/' + changes[0] + '/tasks.md']) == 5
assert checked(core['openspec/changes/' + changes[0] + '/tasks.md']) == 0
for change, expected_checked, expected_unchecked in [
    ('legacy-workspace-dynamic-slot-selection', 5, 0),
    ('legacy-workspace-scatter-prefix-integrity', 0, 5),
    ('legacy-workspace-restart-contract-reconciliation', 0, 5)
]:
    data = core['openspec/changes/' + change + '/tasks.md']
    assert checked(data) == expected_checked and unchecked(data) == expected_unchecked, change
with zipfile.ZipFile(HERE / 'checks.zip') as z:
    assert len(z.namelist()) == len(set(z.namelist())) and z.testzip() is None
    for n, row in scope['artifacts'].items():
        data = z.read(n); assert len(data) == row['bytes'] and sha(data) == row['sha256'], n
    assert len(scope['artifacts']) == 7
    for n, expected in index['adapters'].items(): assert sha(z.read(n)) == expected
    supplement = json.loads(z.read('supplemental-index.json'))
    assert len(supplement['inputs']) == 10
    supplemental = {}
    for row in supplement['inputs']:
        data = z.read('supplemental-inputs/' + row['path'])
        assert len(data) == row['bytes'] and sha(data) == row['sha256'], row['path']
        supplemental[row['path']] = data
    assert unchecked(supplemental['openspec/changes/' + changes[1] + '/tasks.md']) == 3
    assert checked(supplemental['openspec/changes/' + changes[1] + '/tasks.md']) == 0
    context = core['crates/hivebase/src/context.rs'].decode()
    excerpt = json.loads(z.read('context-excerpt.json'))
    assert excerpt['source_sha256'] == sha(context.encode())
    assert excerpt['start_line'] == 12 and excerpt['end_line'] == 197 and excerpt['constant_declarations'] == 26
    constants = re.findall(r'^(pub const [^\n]+?;)', context, re.M)
    expected_fixture = ''.join(context.splitlines(keepends=True)[11:197]) + '\n' + '\n'.join(constants) + '\n'
    assert len(constants) == 26 and z.read('context_fixture.rs') == expected_fixture.encode()
    assert sha(z.read('context_fixture.rs')) == excerpt['fixture_sha256']
    adapter = z.read('observe.rs').decode()
    assert '/crates/hivebase/src/lifecycle.rs"] mod lifecycle;' in adapter
    assert '/crates/hivebase/src/alloc.rs"] mod alloc;' in adapter
    assert '#[cfg(feature="original-allocator")]' in adapter
    assert 'std::alloc::alloc_zeroed(layout)' in adapter and 'mod mmu {' in adapter and 'mod frames {' in adapter
    for mode, expected_count in [('memory', 3), ('allocator', 4)]:
        dependencies = set(re.findall(r'/[^\s]+\.rs', z.read('observe-' + mode + '.d').decode()))
        assert len(dependencies) == expected_count
        assert any(p.endswith('/crates/hivebase/src/lifecycle.rs') for p in dependencies)
        assert any(p.endswith('/context_fixture.rs') for p in dependencies)
        assert any(p.endswith('/observe.rs') for p in dependencies)
        assert any(p.endswith('/crates/hivebase/src/alloc.rs') for p in dependencies) == (mode == 'allocator')
    commands = json.loads(z.read('commands.json')); rows = commands['commands']
    assert len(rows) == scope['command_count'] == 14
    for row in rows:
        assert row['rc'] == 0 and row['before_drift'] == row['after_drift'] == []
        assert row['adapter_sha256'] == index['adapters']
        assert 'validation/' + row['stdout'] in z.namelist() and 'validation/' + row['stderr'] in z.namelist()
    assert rows[0]['argv'][1:] == ['-vV']
    assert 'rustc 1.98.1' in z.read('validation/' + rows[0]['stdout']).decode()
    for row, mode in zip(rows[1:3], ['memory', 'allocator']):
        assert '--test' in row['argv'] and '--emit' in row['argv']
        assert row['argv'][row['argv'].index('-o') + 1].endswith('/observe-' + mode)
        assert ('--cfg' in row['argv']) == (mode == 'allocator')
        if mode == 'allocator': assert row['argv'][-2:] == ['--cfg', 'feature="original-allocator"']
    names = [
        'memory_observations::destroy_create_reuses_unscrubbed_image_tail',
        'memory_observations::fresh_identity_fixture_copies_image_only',
        'memory_observations::restart_reloads_image_and_resets_context',
        'memory_observations::running_destroy_refuses_without_releasing_resources',
        'allocator_observations::exhausted_pt_rolls_back_original_region',
        'allocator_observations::full_guest_table_rolls_back_original_region_and_pt',
        'allocator_observations::region_denial_preserves_pt_and_guest_slots',
        'allocator_observations::empty_image_create_and_ready_destroy_return_resources'
    ]
    for row, name in zip(rows[3:11], names):
        assert row['argv'][1:] == [name, '--exact', '--test-threads=1', '--nocapture']
        assert row['test_counts'] == {'passed': 1, 'failed': 0, 'ignored': 0, 'measured': 0, 'filtered': 3}
        assert 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out;' in z.read('validation/' + row['stdout']).decode()
    assert 'OBS reuse same_region=true new_ready=true old_image_tail=true old_marker_tail=true image_len=16' in z.read('validation/' + rows[3]['stdout']).decode()
    for row, change in zip(rows[11:], [changes[0], 'poc-to-target-cutover', changes[1]]):
        assert row['argv'][1:] == ['validate', change, '--strict']
    assert rows[13]['guarded_input_count'] == 36 and rows[13]['supplemental_guarded_input_count'] == 10
    assert all('guarded_input_count' not in r for r in rows[:13])
    # run.py's first-phase guard covers the frozen 26-input index; the later script adds the 10 inputs.
    assert "for r in index['inputs']" in z.read('run.py').decode()
    assert "index['inputs']+rows" in z.read('supplement.py').decode()
    timestamp = datetime.datetime.fromisoformat
    assert timestamp(index['utc']) <= timestamp(rows[0]['utc_started'])
    assert timestamp(rows[12]['utc_finished']) <= timestamp(supplement['utc']) <= timestamp(rows[13]['utc_started'])
    for key, expected in [('compilations', 2), ('new_observations', 8), ('original_module_tests', 0), ('cargo_runs', 0), ('qemu_runs', 0)]:
        assert commands[key] == scope[key] == expected
    inventory = json.loads(z.read('luna/inventory.json'))
    assert inventory['head_stable'] and inventory['input_hashes_stable']
    assert inventory['head_before'] == inventory['head_after'] == index['head']
    assert len(inventory['source_hashes']) == 5 and len(inventory['change_document_hashes']) == 9
    frozen = {**core, **supplemental}
    for group in ['source_hashes', 'change_document_hashes']:
        for path, row in inventory[group].items():
            assert len(frozen[path]) == row['bytes'] and sha(frozen[path]) == row['sha256'], path
    assert all(n in z.namelist() for n in ['atlas.json', 'luna/inventory.md', 'freeze.py', 'package.py'])
assert [r['id'] for r in scope['clauses']] == [f'LC{i:02d}' for i in range(1, 19)]
assert scope['new_findings'] == 2 and scope['runtime_findings'] == scope['documentation_findings'] == 1
assert scope['new_repair_proposals'] == changes and scope['unchecked_repair_tasks'] == 8 and scope['strict_commands'] == 3
assert scope['findings'] == [{'change': changes[0], 'priority': 'P2', 'unchecked_tasks': 5}, {'change': changes[1], 'priority': 'P3', 'unchecked_tasks': 3}]
for key in ['original_lifecycle_imported_whole', 'original_allocator_imported_in_allocator_mode', 'context_is_exact_pure_excerpt',
            'memory_allocator_is_fixture', 'mmu_and_frame_accounting_are_fixtures', 'host_owned_backing_content_observed', 'whole_os_goal_remains_active']:
    assert scope[key]
for key in ['full_hivebase_crate_compiled', 'hardware_execution', 'guest_content_read', 'formal_scrub_executed',
            'product_files_modified', 'original_tasks_specs_architecture_modified']:
    assert not scope[key]
assert len(pub['owned_documents']) == 9 and len(pub['navigation']) == 2
assert pub['baseline_head'] == index['head']
assert not pub['implementation_files_modified'] and not pub['original_tasks_specs_architecture_modified']
for path, row in pub['owned_documents'].items():
    data = (ROOT / path).read_bytes(); assert len(data) == row['bytes'] and sha(data) == row['sha256'], path
    if path.endswith('20261004-legacy-guest-lifecycle.md'):
        clauses = []
        for line in data.decode().splitlines():
            match = re.match(r'\| (LC\d\d) \| (.+) \| (.+) \|$', line)
            if match: clauses.append(dict(zip(['id', 'contract', 'judgment'], match.groups())))
        assert clauses == scope['clauses']
current = {}
if args.current:
    drift = []; source_drift = []; supplemental_drift = []
    for row in index['inputs']:
        p = ROOT / row['path']; data = p.read_bytes() if p.is_file() else b''
        if row['path'] in pub['navigation']:
            for insertion in pub['navigation'][row['path']]['insertions']:
                exact = insertion['text'].encode(); assert data.count(exact) == 1; data = data.replace(exact, b'', 1)
        if sha(data) != row['sha256']:
            drift.append(row['path'])
            if row['kind'] == 'source': source_drift.append(row['path'])
    for row in supplement['inputs']:
        p = ROOT / row['path']; data = p.read_bytes() if p.is_file() else b''
        if sha(data) != row['sha256']: supplemental_drift.append(row['path'])
    current = {'core_input_drift': drift, 'source_drift': source_drift, 'supplemental_input_drift': supplemental_drift,
               'limits': 'Byte comparison only; no new test or boot evidence.'}
print(json.dumps({'frozen_evidence': 'PASS', 'core_inputs': 26, 'source_inputs': 12, 'supplemental_inputs': 10,
                  'clauses': 18, 'host_observations': 8, 'strict_commands': 3, 'original_module_tests': 0,
                  'qemu_runs': 0, 'runtime_findings': 1, 'documentation_findings': 1,
                  'unchecked_repair_tasks': 8, 'current': current}, ensure_ascii=False, indent=2))
