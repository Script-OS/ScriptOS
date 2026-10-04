#!/usr/bin/env python3
"""Verify archived bytes and recorded checks; never execute archived OS code."""
import argparse, hashlib, json, pathlib, re, zipfile
E = pathlib.Path(__file__).resolve().parent
ROOT = E.parents[5]
def sha(b): return hashlib.sha256(b).hexdigest()
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true'); opt = parser.parse_args()
m = json.loads((E / 'manifest.json').read_text())
assert len(m['members']) == m['member_count']
for r in m['members']:
    b = (E / r['path']).read_bytes()
    assert len(b) == r['bytes'] and sha(b) == r['sha256'], r['path']
groups = [('inputs.zip', 'input-index.json', 35),
          ('initial-proposal-inputs.zip', 'initial-proposal-input-index.json', 3),
          ('proposal-inputs.zip', 'proposal-input-index.json', 4)]
drift, counts = {}, {}
with zipfile.ZipFile(E / 'checks.zip') as checks:
    assert len(checks.namelist()) == len(set(checks.namelist()))
    for archive, index_name, expected in groups:
        rows = json.loads(checks.read(index_name))['inputs']; assert len(rows) == expected
        counts[archive] = len(rows)
        with zipfile.ZipFile(E / archive) as z:
            assert len(z.namelist()) == expected and set(z.namelist()) == {r['path'] for r in rows}
            for r in rows:
                b = z.read(r['path'])
                assert len(b) == r['bytes'] and sha(b) == r['sha256'], (archive, r['path'])
            if opt.current:
                drift[archive] = [r['path'] for r in rows if not (ROOT / r['path']).is_file()
                    or sha((ROOT / r['path']).read_bytes()) != r['sha256']]
    index = json.loads(checks.read('input-index.json'))
    source = [r for r in index['inputs'] if r['source']]
    assert len(source) == 4 and all(r['equals_head'] for r in source)
    assert sum(not r['tracked_at_head'] for r in index['inputs']) == 18
    initial = json.loads(checks.read('initial-commands.json'))
    corrected = json.loads(checks.read('corrected-command.json'))
    successful = json.loads(checks.read('commands.json'))
    assert len(initial) == 7 and [c['rc'] for c in initial] == [0, 0, 0, 0, 0, 0, 1]
    assert corrected['rc'] == 0 and successful == initial[:6] + [corrected]
    assert corrected['argv'] == initial[-1]['argv']
    assert corrected['name'].startswith('08-') and initial[-1]['name'].startswith('07-')
    for c in initial + [corrected]:
        assert not c['before_drift'] and not c['after_drift']
        assert 'validate' in c['argv'] and '--strict' in c['argv']
        assert c['name'] + '.stdout' in checks.namelist() and c['name'] + '.stderr' in checks.namelist()
    error = checks.read(initial[-1]['name'] + '.stderr').decode()
    assert 'skip_specs: true' in error and '.openspec.yaml' in error
    witness = json.loads(checks.read('borrow-witness.json'))
    assert witness['shortest_chain_lines'] == [981, 993, 1113, 1121, 566, 1019, 1069, 442]
    assert not witness['invalid_reference_execution'] and witness['original_tests'] == witness['qemu_runs'] == 0
    with zipfile.ZipFile(E / 'inputs.zip') as z:
        b = z.read(witness['source']); assert sha(b) == witness['source_sha256']
        lines = b.decode().splitlines()
        for fact in witness['physical_line_facts']:
            assert lines[fact['line'] - 1].strip() == fact['text']
        fields = z.read('crates/shared/src/lib.rs').decode().splitlines()[356:361]
        assert fields == witness['message_fields'] and not any('UnsafeCell' in s for s in fields)
    scope = json.loads(checks.read('scope.json'))
    assert scope['items'] == ['VP%02d' % i for i in range(1, 19)]
    assert scope['new_p2_findings'] == 1 and scope['new_unimplemented_tasks'] == 4
    results = json.loads(checks.read('results.json'))
    assert results['head'] == index['head'] == m['baseline_head']
    assert results['strict_commands'] == 7 and results['strict_attempts'] == 8
    assert results['initial_metadata_rejection'] == 1 and results['all_rc_zero']
    assert results['initial_guarded_selected_inputs'] == 38 and results['guarded_inputs_at_corrected_validation'] == 39
    assert results['original_tests'] == results['rust_builds'] == results['qemu_runs'] == 0
    assert not results['source_drift'] and not results['product_implementation_changes']
    luna = json.loads(checks.read('luna-inventory.json')); comparison = json.loads(checks.read('luna-comparison.json'))
    assert comparison['all_match_root_frozen_inputs'] and not luna['capture']['service_vfs_source_drift']
    assert [s['line'] for s in luna['call_sites']['recv_msg_mut']] == [964, 981, 1069]
    assert [s['line'] for s in luna['call_sites']['shutdown_flow']] == [478, 566, 893, 994]
    with zipfile.ZipFile(E / 'proposal-inputs.zip') as z:
        task_paths = [n for n in z.namelist() if n.endswith('/tasks.md')]; assert len(task_paths) == 1
        tasks = z.read(task_paths[0]).decode()
        assert len(re.findall(r'^- \[ \]', tasks, re.M)) == 4 and '- [x]' not in tasks
        metadata = z.read('openspec/changes/legacy-vfs-request-borrow-lifetime/.openspec.yaml').decode()
        assert 'skip_specs: true' in metadata
pub = json.loads((E / 'publication.json').read_text())
assert len(pub['owned_documents']) == 5
for path, r in pub['owned_documents'].items(): assert sha((ROOT / path).read_bytes()) == r['sha256'], path
for path, r in pub['navigation'].items():
    text = (ROOT / path).read_text()
    assert all(i['text'] in text for i in r['insertions']), path
    assert all(i['new'] in text and i['old'] not in text for i in r['replacements']), path
print(json.dumps({'archive_verified': True, 'input_group_counts': counts, 'scope_items': 18,
    'new_confirmed_p2': 1, 'unimplemented_tasks': 4, 'strict_successes': 7, 'strict_attempts': 8,
    'original_tests': 0, 'rust_builds': 0, 'qemu_runs': 0,
    'current_drift': drift if opt.current else 'not requested'}, ensure_ascii=False))
