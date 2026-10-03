#!/usr/bin/env python3
"""Read-only integrity checks for the captured audit, not a test runner."""
import hashlib, json, pathlib, re, sys, tomllib, zipfile

E = pathlib.Path(__file__).resolve().parent
R = E.parents[5]
sha = lambda b: hashlib.sha256(b).hexdigest()
read = lambda n: json.loads((E / n).read_text())
M, B, P = read('manifest.json'), read('baseline.json'), read('publication.json')
for n, h in M['members'].items():
    assert sha((E / n).read_bytes()) == h, n

with zipfile.ZipFile(E / 'frozen-inputs.zip') as z:
    assert set(z.namelist()) == set(B['inputs'])
    frozen = {n: z.read(n) for n in z.namelist()}
for n, h in B['inputs'].items():
    assert sha(frozen[n]) == h, n
I = read('inventory.json')
for x in I['physical_sources'] + I['fixtures']:
    assert sha(frozen[x['path']]) == x['sha256'], x['path']
for t in I['tests']:
    lines = frozen[t['file']].decode().splitlines()
    assert lines[t['attribute_line'] - 1].strip() == t['attribute'], t
    assert re.search(r'fn\s+' + re.escape(t['name']) + r'\(', lines[t['fn_line'] - 1]), t

with zipfile.ZipFile(E / 'raw-execution.zip') as z:
    raw = {n: z.read(n) for n in z.namelist()}
assert {n: sha(b) for n, b in raw.items()} == read('raw-members.json')
root = {(p['name'], p['version'], p.get('source'), p.get('checksum'))
        for p in tomllib.loads(frozen['Cargo.lock'].decode())['package']}
actual = {(p['name'], p['version'], p.get('source'), p.get('checksum'))
          for p in tomllib.loads(raw['Cargo.lock'].decode())['package']
          if p['name'] != 'provenance-host-harness'}
assert actual <= root and len(actual) == 38
X = json.loads(raw['runs.json'])
commands = [c for c in X['commands'] if 'argv' in c]
assert len(commands) == 77 and sum(c['returncode'] != 0 for c in commands) == 14
for c in commands:
    assert c['baseline_before']['all_match'] and c['baseline_after']['all_match']
expected = read('expected-tests.json')
names = {t['name'] for t in expected}
passed = {n.split('::')[-1] for c in commands if c['returncode'] == 0
          for n in re.findall(r'^test ([^ ]+) \.\.\. ok$', c['stdout'], re.M)}
assert len(names) == 33 and names <= passed
assert read('root-summary.json')['unique_passed'] == len(names)
v = read('validation/execution.json')
assert len(v['commands']) == 2 and v['files_sha256_before'] == v['files_sha256_after']
for c in v['commands']:
    assert c['returncode'] == 0
    assert sha((E / 'validation' / c['stdout_file']).read_bytes()) == c['stdout_sha256']
    assert sha((E / 'validation' / c['stderr_file']).read_bytes()) == c['stderr_sha256']

if '--current' in sys.argv:
    for n, h in M['owned_documents'].items():
        assert sha((R / n).read_bytes()) == h, n
    for n, h in B['inputs'].items():
        if n in M['owned_documents'] or n in P['insertions']:
            continue
        assert sha((R / n).read_bytes()) == h, n
    for n, h in B['foreign_tracked'].items():
        b = (R / n).read_bytes()
        if n in P['insertions']:
            s = P['insertions'][n].encode()
            assert b.count(s) == 1, n
            b = b.replace(s, b'', 1)
        assert sha(b) == h, n
    assert not pathlib.Path(read('cleanup.json')['path']).exists()
with zipfile.ZipFile(E / 'owned-documents.zip') as z:
    owned = {n: z.read(n) for n in z.namelist()}
assert {n: sha(b) for n, b in owned.items()} == M['owned_documents']
report = owned[M['report']].decode()
assert len(re.findall(r'^\| PN\d\d \|', report, re.M)) == 26
tasks = owned['openspec/changes/native-interface-state-reconciliation/tasks.md'].decode()
assert len(re.findall(r'^- \[ \]', tasks, re.M)) == 3
print(json.dumps({'clauses': 26, 'frozen_inputs': len(B['inputs']),
                  'inventory_declarations': len(I['tests']), 'fixtures': len(I['fixtures']),
                  'unique_pass': len(names), 'root_lock_packages': len(actual),
                  'actual_commands': len(commands), 'early_failed_commands': 14,
                  'strict_commands': 2, 'proposed_implementation_tasks_unchecked': 3,
                  'foreign_tracked_preserved': len(B['foreign_tracked'])}))
