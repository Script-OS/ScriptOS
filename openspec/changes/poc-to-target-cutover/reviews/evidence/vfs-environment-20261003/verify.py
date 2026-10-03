#!/usr/bin/env python3
"""Verify the bounded, recorded audit; this does not execute OS tests."""
from pathlib import Path
import hashlib
import json
import re
import subprocess
import zipfile

e = Path(__file__).resolve().parent
repo = e.parents[5]
sha = lambda data: hashlib.sha256(data).hexdigest()
m = json.loads((e / 'manifest.json').read_text())
for entry in m['evidence_files']:
    data = (e / entry['path']).read_bytes()
    assert len(data) == entry['bytes'] and sha(data) == entry['sha256'], entry['path']
report = (repo / m['report']['path']).read_bytes()
assert sha(report) == m['report']['sha256']
assert re.findall(r'^\|\s*(V\d\d)\s*\|', report.decode(), re.M) == [f'V{i:02}' for i in range(1, 28)]

base = json.loads((e / 'baseline.json').read_text())
source = {}
for path, entry in base['inputs'].items():
    if entry['immutable']:
        data = subprocess.check_output(['git', 'show', f"{base['head']}:{path}"], cwd=repo)
        assert sha(data) == entry['sha256'], path
        source[path] = data
for segment in json.loads((e / 'source-slices.json').read_text())['segments']:
    data = source[segment['path']]
    assert sha(data) == segment['source_sha256']
    lines = data.decode().splitlines()
    expected = [{'line': i, 'text': lines[i - 1]} for i in range(segment['start'], segment['end'] + 1)]
    assert segment['lines'] == expected

inventory = json.loads((e / 'inventory.json').read_text())
for declaration in inventory['test_declarations']:
    path = str(Path(declaration['path']).relative_to(repo))
    lines = source[path].decode().splitlines()
    assert lines[declaration['line'] - 1].strip() == '#[test]'
    assert any(f"fn {declaration['name']}" in text for text in lines[declaration['line']:declaration['line'] + 4])
assert len(inventory['test_declarations']) == 32

raw = json.loads((e / 'raw-execution-members.json').read_text())['members']
with zipfile.ZipFile(e / 'raw-execution.zip') as archive:
    assert sorted(archive.namelist()) == sorted(x['path'] for x in raw)
    for member in raw:
        data = archive.read(member['path'])
        assert len(data) == member['bytes'] and sha(data) == member['sha256']
    execution = json.loads((e / 'execution-summary.json').read_text())
    actual = []
    for command in execution['commands']:
        assert command['rc'] == 0 and command['passed_test_count'] > 0
        stdout = archive.read('host/' + command['stdout_file']).decode()
        names = re.findall(r'^test (\S+) \.\.\. ok$', stdout, re.M)
        assert names == command['passed_test_names']
        actual.extend(names)
    assert len(actual) == len(set(actual)) == 27
    observation = json.loads((e / 'observation.json').read_text())
    assert [run['exit_code'] for run in observation['runs']] == [0, 0]
    assert sha((e / 'observer.rs').read_bytes()) == observation['observer_sha256']
    records = [json.loads(line) for line in archive.read('observation/observe.stdout').decode().splitlines()]
    assert records == observation['observations'] and len(records) == 10
    by_id = {record['id']: record for record in records}
    for name in ['ram_live_file', 'fat_live_file']:
        assert by_id[name]['after_reuse'] == 'replacement'
        assert by_id[name]['replacement_after_old_write'] == 'old-writer'
    assert by_id['ram_live_directory']['after_kind'] == 'File'
    assert by_id['ram_neighbor_control']['bytes'] == 'neighbor'
    assert by_id['ram_offset_8193']['result'] == 'Err(BadPath)'
    assert by_id['ram_offset_8193']['bytes'] == 'original'
    assert by_id['ram_offset_4294967296']['bytes'] == 'X'
    assert by_id['ram_offset_4294967297']['bytes'] == 'oXiginal'
    assert by_id['ram_offset_18446744073709551615']['bytes'] == 'originalX'

for doc in json.loads((e / 'documentation-context.json').read_text())['documents']:
    data = doc['text'].encode()
    assert len(data) == doc['bytes'] and sha(data) == doc['sha256']
pagination = json.loads((e / 'pagination.json').read_text())
assert [run['exit_code'] for run in pagination['runs']] == [0, 0, 0]
assert sha((e / 'pagination-observer.rs').read_bytes()) == pagination['source_sha256']
pagination_members = json.loads((e / 'pagination-execution-members.json').read_text())['members']
with zipfile.ZipFile(e / 'pagination-execution.zip') as archive:
    assert sorted(archive.namelist()) == sorted(item['path'] for item in pagination_members)
    for member in pagination_members:
        data = archive.read(member['path'])
        assert len(data) == member['bytes'] and sha(data) == member['sha256']
    parsed = []
    for line in archive.read('observe.stdout').decode().splitlines():
        match = re.fullmatch(r'offset=(\d+) (".*")', line)
        assert match
        value = json.loads(match.group(2))
        parsed.append({'offset': int(match.group(1)), 'entries': value.split(',') if value else []})
    base_entries = parsed[0]['entries']
    expected = [dict(case, expected=base_entries[case['offset']:],
                     matches_expected=case['entries'] == base_entries[case['offset']:]) for case in parsed]
    assert expected == pagination['cases'] and len(expected) == 5
    assert [case['matches_expected'] for case in expected] == [True, False, False, False, False]
print(json.dumps({'evidence_members': len(m['evidence_files']), 'clauses': 27,
                  'immutable_inputs': len(source), 'test_declarations': 32,
                  'actual_unique_tests': 27, 'raw_members': len(raw), 'observations': 10,
                  'pagination_raw_members': len(pagination_members), 'pagination_offsets': 5}))
