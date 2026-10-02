#!/usr/bin/env python3
"""Read-only identities and execution-scope verifier; does not run Cargo or QEMU."""
import datetime
import gzip
import hashlib
import json
import re
import subprocess
from pathlib import Path

EVIDENCE = Path(__file__).resolve().parent
ROOT = EVIDENCE.parents[5]
manifest = json.loads((EVIDENCE / 'manifest.json').read_text())
sha = lambda data: hashlib.sha256(data).hexdigest()
actual = {p.relative_to(EVIDENCE).as_posix() for p in EVIDENCE.rglob('*')
          if p.is_file() and p.name != 'manifest.json'}
assert actual == set(manifest['files']), 'evidence member set changed'
for name, fact in manifest['files'].items():
    data = (EVIDENCE / name).read_bytes()
    assert len(data) == fact['bytes'] and sha(data) == fact['sha256'], name
for name, fact in manifest['original_stderr'].items():
    data = gzip.decompress((EVIDENCE / name).read_bytes())
    assert len(data) == fact['bytes'] and sha(data) == fact['sha256'], name
    assert b'panicked at' not in data, name
for name, fact in manifest['unchanged_inputs'].items():
    data = (ROOT / name).read_bytes()
    baseline = subprocess.check_output(['git', 'show', f"{manifest['baseline']}:{name}"], cwd=ROOT)
    assert data == baseline and sha(data) == fact['sha256'] and len(data) == fact['bytes'], name

def recorded_hashes(name):
    text = (EVIDENCE / name).read_text()
    assert f"HEAD={manifest['baseline']}" in text
    return dict((path, digest) for digest, path in re.findall(r'^([a-f0-9]{64})  (.+)$', text, re.M))

before = recorded_hashes('identity-before.txt')
assert len(before) == 23 and before == recorded_hashes('identity-after.txt')
assert 'tracked_unstaged_after_rc=0' in (EVIDENCE / 'identity-after.txt').read_text()
assert 'index_after_rc=0' in (EVIDENCE / 'identity-after.txt').read_text()
extra = recorded_hashes('04-shared-codec-before.txt')
assert len(extra) == 4 and extra == recorded_hashes('04-shared-codec-after.txt')
for name, digest in {**before, **extra}.items():
    assert manifest['unchanged_inputs'][name]['sha256'] == digest

unique = set()
for command in manifest['commands']:
    name = command['name']
    text = (EVIDENCE / (name + '.stdout')).read_text()
    executed = sorted(re.findall(r'^test (\S+) \.\.\. ok$', text, re.M))
    assert executed == command['executed_tests']
    assert len(set(executed)) == len(executed) == command['passed']
    result = re.search(r'test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; (\d+) filtered out;', text)
    assert result and tuple(map(int, result.groups())) == (command['passed'], command['filtered'])
    expected = set()
    for prefix, source in command['modules'].items():
        declarations = re.findall(r'#\[test\]\s*(?:#\[[\s\S]*?\]\s*)*fn\s+(\w+)\s*\(', (ROOT / source).read_text())
        expected.update(prefix + fn for fn in declarations)
    assert expected == set(executed), f'{name}: physical test declarations differ'
    unique.update(command['package'] + '::' + fn for fn in executed)
    metadata = (EVIDENCE / (name + '.meta')).read_text()
    assert '\nrc=0\n' in metadata and 'RUST_MIN_STACK=67108864' in metadata
    assert str(ROOT / manifest['owned_cargo_target']) in metadata
    times = dict(re.findall(r'^(start_utc|end_utc)=(.+)$', metadata, re.M))
    start, end = [datetime.datetime.strptime(times[key], '%Y-%m-%dT%H:%M:%SZ') for key in ('start_utc', 'end_utc')]
    assert start <= end
assert len(unique) == manifest['unique_host_tests'] == 142
assert 'total_selected_tests=129' in (EVIDENCE / 'results-summary.txt').read_text()
assert 'total=142 passed' in (EVIDENCE / 'results-summary-with-shared-codecs.txt').read_text()

plan_record = json.loads((EVIDENCE / 'task-input.json').read_text())
assert plan_record['baseline'] == manifest['baseline']
plan = subprocess.check_output(['git', 'show', f"{manifest['baseline']}:{plan_record['plan_path']}"], cwd=ROOT)
assert sha(plan) == plan_record['plan_sha256']
lines = plan.decode().splitlines(keepends=True)
for section in plan_record['sections']:
    excerpt = ''.join(lines[section['first_line']-1:section['last_line']])
    assert excerpt == section['text'] and sha(excerpt.encode()) == section['sha256']
    assert excerpt.startswith('### ' + section['section'])
assert not (ROOT / manifest['owned_cargo_target']).exists()
assert 'ABSENT before runs' in (EVIDENCE / 'owned-target-state.txt').read_text()
for name, size in [('cleanup', 988248), ('cleanup-fourth', 130952)]:
    assert (EVIDENCE / (name + '-result.txt')).read_text().strip() == 'cleanup=CONFIRMED absent'
    assert int((EVIDENCE / (name + '-du.txt')).read_text().split()[0]) == size
    assert '\nrc=0\n' in (EVIDENCE / (name + '.meta')).read_text()
for source in ('frame_ledger.rs', 'workspace_memory.rs'):
    assert str(ROOT / 'crates/hivebase/src' / source) in (EVIDENCE / 'hs-harness/src/lib.rs').read_text()
assert '[workspace]' in (EVIDENCE / 'hs-harness/Cargo.toml').read_text()
assert manifest['hardware_executed_this_round'] is False and manifest['implementation_repairs'] == 0
delivery = json.loads((EVIDENCE / 'delivery-checks.json').read_text())
assert delivery['status'] == 'passed within explicit raw-byte exclusions'
assert delivery['local_links']['broken'] == []
assert all(item['rc'] == 0 for item in delivery['openspec_strict'])
assert delivery['scoped_diff_check']['rc'] == 0
print(json.dumps({'evidence_files': len(actual), 'unchanged_inputs': len(manifest['unchanged_inputs']),
                  'commands': 4, 'host_tests_unique_passed': len(unique), 'stderr_panics': 0,
                  'hardware_executed': False, 'implementation_repairs': 0, 'owned_cargo_target_absent': True}))
