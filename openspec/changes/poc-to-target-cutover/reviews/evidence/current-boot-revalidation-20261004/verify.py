#!/usr/bin/env python3
import argparse
import hashlib
import json
from pathlib import Path
import re
import zipfile

E = Path(__file__).resolve().parent
ROOT = E.parents[5]
def sha(raw):
    return hashlib.sha256(raw).hexdigest()
def read(name):
    return json.loads((E / name).read_text())

parser = argparse.ArgumentParser()
parser.add_argument('--current', action='store_true')
args = parser.parse_args()
index = read('input-index.json')
assert len(index) == 631
with zipfile.ZipFile(E / 'inputs.zip') as inputs:
    assert set(inputs.namelist()) == set(index)
    for rel, row in index.items():
        raw = inputs.read(rel)
        assert len(raw) == row['bytes'] and sha(raw) == row['sha256'], rel
        if args.current:
            assert sha((ROOT / rel).read_bytes()) == row['sha256'], rel
    checked = inputs.read('machines/qemu-virt-m1-profile.rs')
with zipfile.ZipFile(E / 'artifacts.zip') as artifacts:
    records = read('artifacts.json')
    assert len(records) == 29 and set(artifacts.namelist()) == set(records)
    for member, row in records.items():
        raw = artifacts.read(member)
        assert len(raw) == row['bytes'] and sha(raw) == row['sha256'], member
compiled = read('compiled-inputs.json')
assert len(compiled['dependency_files']) == 496
assert len(compiled['local_paths']) == 308 and not compiled['unfrozen']
assert set(compiled['local_paths']).issubset(index)
with zipfile.ZipFile(E / 'dependency-files.zip') as deps:
    assert set(deps.namelist()) == set(compiled['dependency_files'])
    for member, row in compiled['dependency_files'].items():
        raw = deps.read(member)
        assert len(raw) == row['bytes'] and sha(raw) == row['sha256']
with zipfile.ZipFile(E / 'execution.zip') as execution:
    assert not any(name.endswith('.der') for name in execution.namelist())
    a = execution.read('profile-a.rs')
    assert a == execution.read('profile-b.rs') and a != checked
    assert sha(a) == 'a25872c1621cfc3243d06339f88784a368c2eb14ee8ec686b0407b26d89d3b3d'
    assert sha(checked) == 'c620fc87905694e505c2be577ddfc7bbc0285c19bceaf49ebc784f303a7b1dd0'
    diff = execution.read('profile.diff').decode()
    assert len([line for line in diff.splitlines() if line.startswith('+') and not line.startswith('+++')]) == 17
    changes = json.loads(execution.read('luna/profile-comparison.json'))['profiles']['changed_roles_vs_machine_profile']
    assert [row['root_role_id'] for row in changes] == [6,7,9,10,11]
    assert sum(len(row['changed_fields']) for row in changes) == 17
    for member, expected in (('01-formal-abi.json',1), ('02-original-verdict-tests.json',0), ('03-locked-firmware.json',0),
                             ('04-observer-types.json',0), ('05-profile-a.json',0), ('05-profile-b.json',0),
                             ('06-strict-proposal.json',0), ('07-strict-umbrella.json',0)):
        record = json.loads(execution.read(member))
        assert record['returncode'] == expected
        assert not record['before']['changed'] and not record['before']['added']
        assert not record['after']['changed'] and not record['after']['added']
    log = execution.read('01-formal-abi.log').decode()
    assert 'generated eleven-root C4 profile does not match machines/qemu-virt-m1-profile.rs' in log
    assert 'formal ABI host/cross/ELF/debt enforced gates passed' not in log
    assert 'formal ABI host/cross/ELF/debt and signed raw-image gates passed' not in log
census = read('test-census.json')
assert census['passed_test_executions'] == 3525 and census['ignored_test_executions'] == 7
assert census['guest_runs'] == 0 and not census['unique_test_count_claimed']
cleanup = read('cleanup.json')
assert cleanup['file_bytes_before_cleanup'] == 1793003996 and not cleanup['exists_after']
assert not cleanup['foreign_cache_removed'] and cleanup['artifact_archive_read_verified_before_cleanup']
pub = read('publication.json')
assert not pub['implementation_edits']
if args.current:
    for rel, row in pub['owned_documents'].items():
        assert sha((ROOT / rel).read_bytes()) == row['sha256'], rel
    for rel, row in pub['navigation'].items():
        text = (ROOT / rel).read_text()
        for insertion in row['insertions']:
            assert text.count(insertion['text']) == 1
            text = text.replace(insertion['text'], '', 1)
        assert sha(text.encode()) == row['working_before_sha256'], rel
for rel, row in read('manifest.json').items():
    raw = (E / rel).read_bytes()
    assert len(raw) == row['bytes'] and sha(raw) == row['sha256'], rel
print(json.dumps({'status':'passed','mode':'current' if args.current else 'frozen','input_files':631,
                  'artifact_files':29,'depfiles':496,'compiled_local_paths':308,'changed_profile_fields':17,
                  'formal_gate_rc':1,'guest_runs':0}))
