#!/usr/bin/env python3
"""Read-only verification of preserved Native heap audit evidence."""
from pathlib import Path
import datetime, hashlib, json, re, subprocess

DST = Path(__file__).resolve().parent
ROOT = DST.parents[5]
M = json.loads((DST / 'manifest.json').read_text())
sha = lambda b: hashlib.sha256(b).hexdigest()
blob = lambda p: subprocess.check_output(['git', 'show', f"{M['baseline']}:{p}"], cwd=ROOT)
files = {f['path']: f for f in M['files']}
assert set(files) == {str(p.relative_to(DST)) for p in DST.rglob('*') if p.is_file() and p.name != 'manifest.json'}
for name, fact in files.items():
    raw = (DST / name).read_bytes()
    assert len(raw) == fact['bytes'] and sha(raw) == fact['sha256'], name
for fact in M['unchanged_inputs']:
    raw = (ROOT / fact['path']).read_bytes()
    assert raw == blob(fact['path'])
    assert len(raw) == fact['bytes'] and sha(raw) == fact['sha256']
parse_hashes = lambda name: {p: h for h, p in re.findall(r'^([0-9a-f]{64})  (.+)$', (DST / name).read_text(), re.M)}
before = parse_hashes('hashes-before.txt')
assert before == parse_hashes('hashes-after.txt') and len(before) == 19
for p, digest in before.items():
    assert sha(blob(p)) == digest
assert 'tracked_unstaged_rc=0' in (DST / 'status-before.txt').read_text()
assert 'index_rc=0' in (DST / 'status-before.txt').read_text()
assert 'unstaged_diff_rc=0' in (DST / 'status-after.txt').read_text()
assert 'staged_diff_rc=0' in (DST / 'status-after.txt').read_text()
for name in ['status-before.txt', 'status-after.txt']:
    assert M['baseline'] in (DST / name).read_text()

decl = lambda p, prefix='': {prefix + n for n in re.findall(r'#\[test\]\s*fn\s+(\w+)\s*\(', (ROOT / p).read_text())}
expected = {
    'mem/lib': decl('crates/mem/src/lib.rs', 'tests::') | decl('crates/mem/src/backing_tests.rs', 'backing_tests::'),
    'mem/heap_baseline': decl('crates/mem/tests/heap_baseline.rs'),
    'mem/heap_corruption': decl('crates/mem/tests/heap_corruption.rs'),
    'mem/heap_tests': decl('crates/mem/tests/heap_tests.rs'),
    'mem/doc-tests': set(),
    'runtime-native/lib': decl('crates/runtime-native/src/memory/tests.rs', 'memory::tests::') | decl('crates/runtime-native/src/heap/tests.rs', 'heap::tests::'),
    'scriptos-system-services/lib': decl('crates/system-services/src/bootstrap_heap_tests.rs', 'bootstrap_heap::tests::'),
}
unique = set()
for command in M['commands']:
    prefix = command['prefix']
    out = (DST / f'{prefix}.stdout').read_text()
    blocks = re.split(r'\nrunning \d+ tests\n', out)[1:]
    assert len(blocks) == len(command['targets']) and command['rc'] == 0
    for block, target in zip(blocks, command['targets']):
        names = re.findall(r'^test (\S+) \.\.\. ok$', block, re.M)
        summary = re.search(r'test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; (\d+) filtered out;', block)
        assert summary and list(map(int, summary.groups())) == [target['passed'], target['filtered']]
        assert names == target['names'] and len(names) == len(set(names)) == target['passed']
        assert set(names) == expected[target['target']], target['target']
        unique.update((target['target'], name) for name in names)
    meta = (DST / f'{prefix}.meta').read_text()
    assert 'rc=0\n' in meta and 'RUST_MIN_STACK=67108864' in meta
    assert str(ROOT / M['owned_cargo_target']) in meta
    times = [datetime.datetime.fromisoformat(re.search(rf'^{key}=(.+)$', meta, re.M)[1].replace('Z', '+00:00')) for key in ['start_utc', 'end_utc']]
    assert times[1] >= times[0]
    assert 'panicked at' not in (DST / f'{prefix}.stderr').read_text()
assert len(unique) == M['unique_host_tests_passed'] == 69
assert 'Heap=912 NativeHeap=1136 AnonymousMemory=176 Page=9304' in (DST / '02-runtime-native-memory-heap.stdout').read_text()
task = json.loads((DST / 'task-input.json').read_text())
plan = blob('openspec/changes/poc-to-target-cutover/plan.md')
assert task['baseline'] == M['baseline'] and task['plan_sha256'] == sha(plan)
snippet = ''.join(plan.decode().splitlines(keepends=True)[task['first_line'] - 1:task['last_line']])
assert snippet == task['text'] and sha(snippet.encode()) == task['sha256']
current_plan = (ROOT / 'openspec/changes/poc-to-target-cutover/plan.md').read_text()
assert snippet in current_plan and snippet.startswith('### MEM-HEAP-1 ')
assert 'target_initial_state=ABSENT' in (DST / 'environment.txt').read_text()
assert '495504\t' in (DST / 'cleanup-du.txt').read_text() and 'du_rc=0' in (DST / 'cleanup-du.txt').read_text()
cleanup = (DST / 'cleanup-result.txt').read_text()
assert all(s in cleanup for s in ['remove_rc=0', 'exists=False', 'absence_check_rc=0'])
assert not (ROOT / M['owned_cargo_target']).exists()
assert M['implementation_repairs'] == 0 and M['hardware_executed'] is False
delivery = json.loads((DST / 'delivery-checks.json').read_text())
assert delivery['status'] == 'passed within explicit raw-byte exclusions'
assert delivery['local_links']['broken'] == []
assert all(check['rc'] == 0 for check in delivery['openspec_strict'])
assert delivery['scoped_diff_check']['rc'] == 0
print(json.dumps({'evidence_files': len(files), 'unchanged_inputs': len(M['unchanged_inputs']), 'commands': len(M['commands']), 'host_tests_unique_passed': len(unique), 'stderr_panics': 0, 'hardware_executed': False, 'implementation_repairs': 0, 'owned_cargo_target_absent': True}))
