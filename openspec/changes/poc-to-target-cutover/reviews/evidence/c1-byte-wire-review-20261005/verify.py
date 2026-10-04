#!/usr/bin/env python3
"""Read-only offline evidence verification; never extract or execute the archived code."""
import hashlib
import json
import pathlib
import re
import tarfile

here = pathlib.Path(__file__).resolve().parent
manifest = json.loads((here / 'manifest.json').read_text())
archive = here / manifest['archive']['file']
assert hashlib.sha256(archive.read_bytes()).hexdigest() == manifest['archive']['sha256']
with tarfile.open(archive, 'r:gz') as tar:
    expected = {row['path']: row for row in manifest['members']}
    members = tar.getmembers()
    assert len(members) == len(expected)
    assert {member.name for member in members} == set(expected)
    contents = {}
    for member in members:
        assert member.isfile()
        data = tar.extractfile(member).read()
        row = expected[member.name]
        assert len(data) == row['bytes']
        assert hashlib.sha256(data).hexdigest() == row['sha256'], member.name
        contents[member.name] = data
inventory = json.loads(contents['source-inventory.json'])['source_rows']
assert len(inventory) == 86
for row in inventory:
    data = contents['source/' + row['path']]
    assert hashlib.sha256(data).hexdigest() == row['frozen_final_sha256_expected']
test = json.loads(contents['manifest.json'])
assert test['compile_returncode'] == 0
assert test['listed_test_count'] == 221
for number, count in [(1, 2), (2, 40)]:
    output = contents[f'filtered-{number}.stdout'].decode()
    assert re.search(rf'test result: ok\. {count} passed; 0 failed;', output)
    run = test['filtered_runs'][number - 1]
    assert run['returncode'] == 0
    assert len(run['tests']) == count
    assert all(row['result'] == 'ok' for row in run['tests'])
probe = json.loads(contents['probe/probe-execution.json'])
assert probe['actual_observations_total'] == 12
assert probe['actual_unique_observation_cases'] == 6
for attempt in probe['attempts']:
    assert all(command['returncode'] is None for command in attempt['commands'])
first = contents['probe/initial/run-probe.stdout']
second = contents['probe/run-probe.stdout']
assert first == second
assert len(second.decode().splitlines()) == 6
assert second.decode().count('Err(UnsupportedOperation)') == 2
assert second.decode().count('Ok(CapInvoke(') == 4
published = json.loads(contents['published-candidate.json'])
assert len(published['paths']) == 11
for row in published['paths']:
    assert row['rc'] == 0
    assert hashlib.sha256(contents['published/' + row['path']]).hexdigest() == row['sha256']
assert all(check['rc'] == 0 for check in published['strict'])
report = here.parent.parent / manifest['report']['file']
assert hashlib.sha256(report.read_bytes()).hexdigest() == manifest['report']['sha256']
print(json.dumps({'members': len(members), 'source_inputs': 86, 'tests_passed': 42,
                  'probe_observations': 12, 'probe_unique_cases': 6,
                  'probe_numeric_rc_preserved': False, 'published_paths': 11,
                  'strict_checks': 2, 'report_matches': True}, ensure_ascii=False))
