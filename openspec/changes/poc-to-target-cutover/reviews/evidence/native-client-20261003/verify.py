#!/usr/bin/env python3
"""Verify archived audit inputs/logs; --current also checks the local checkout."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import zipfile


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read_json(path):
    return json.loads(path.read_text())


def checked(data, record):
    assert len(data) == record['bytes'], record
    assert digest(data) == record['sha256'], record


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--current', action='store_true')
    args = parser.parse_args()
    here = Path(__file__).resolve().parent
    root = here.parents[5]
    manifest = read_json(here / 'manifest.json')
    actual_files = {p.relative_to(here).as_posix() for p in here.rglob('*') if p.is_file()}
    assert actual_files == {r['path'] for r in manifest['files']} | {'manifest.json'}
    for record in manifest['files']:
        checked((here / record['path']).read_bytes(), record)

    baseline = read_json(here / 'baseline.json')
    inventory = read_json(here / 'inventory.json')
    publication = read_json(here / 'publication.json')
    root_summary = read_json(here / 'root-summary.json')
    with zipfile.ZipFile(here / 'frozen-inputs.zip') as archive:
        assert len(archive.namelist()) == len(set(archive.namelist())) == 174
        assert set(archive.namelist()) == {r['path'] for r in baseline['inputs']}
        frozen = {r['path']: archive.read(r['path']) for r in baseline['inputs']}
    for record in baseline['inputs']:
        checked(frozen[record['path']], record)
    assert len(baseline['foreign_tracked']) == 34
    assert set(baseline['foreign_tracked']) <= set(frozen)
    for record in inventory['files']:
        checked(frozen[record['path']], record)
    assert len(inventory['files']) == 23

    declarations = {}
    for path, tests in inventory['tests'].items():
        lines = frozen[path].decode().splitlines()
        prefix = 'trap::tests::' if path.endswith('/trap.rs') else (
            'tests::' if path.endswith('runtime-native/src/lib.rs') else 'kernel_abi::tests::')
        for test in tests:
            assert lines[test['attribute_line'] - 1].strip() == '#[test]'
            assert re.search(r'\bfn\s+' + re.escape(test['name']) + r'\s*\(',
                             lines[test['fn_line'] - 1])
            name = prefix + test['name']
            assert name not in declarations
            declarations[name] = {'path': path, **test}
    assert len(declarations) == 54

    observed = []
    with zipfile.ZipFile(here / 'raw-execution.zip') as archive:
        assert len(archive.namelist()) == len(set(archive.namelist()))
        execution = json.loads(archive.read('host/execution.json'))
        assert len(execution['commands']) == 2
        for command in execution['commands']:
            assert command['returncode'] == 0
            for stream in ['stdout', 'stderr']:
                data = archive.read('host/' + command[stream + '_path'])
                checked(data, {'bytes': command[stream + '_bytes'],
                               'sha256': command[stream + '_sha256']})
            tests = re.findall(r'^test ([\w:]+) \.\.\. (ok|FAILED|ignored)$',
                               archive.read('host/' + command['stdout_path']).decode(), re.M)
            assert len(tests) == (15 if command['index'] == 1 else 39)
            assert all(status == 'ok' and name in declarations for name, status in tests)
            observed.extend(name for name, _ in tests)
            for phase in ['before_hashes', 'after_hashes']:
                snapshot = {r['path']: r for r in command[phase]}
                for record in baseline['inputs']:
                    assert snapshot[record['path']]['sha256'] == record['sha256']
        observer = read_json(here / 'observer-execution.json')
        assert [c['returncode'] for c in observer['commands']] == [1, 0, 0]
        for command in observer['commands']:
            assert command['baseline_before_match'] and command['baseline_after_match']
            for stream, record in command['logs'].items():
                checked(archive.read('observer/' + record['path']), record)
        assert b'E0514' in archive.read('observer/observer-command-1.stderr')
        assert observer['final_compile_succeeded']
    assert len(observed) == len(set(observed)) == 54
    assert set(observed) == set(declarations)
    summary_names = set()
    for test in root_summary['tests']:
        prefix = 'trap::tests::' if test['path'].endswith('/trap.rs') else (
            'tests::' if test['path'].endswith('runtime-native/src/lib.rs') else 'kernel_abi::tests::')
        name = prefix + test['name']
        assert {k: test[k] for k in declarations[name]} == declarations[name]
        assert test['status'] == 'ok'
        summary_names.add(name)
    assert summary_names == set(observed)
    assert digest((here / 'observer.rs').read_bytes()) == observer['source_sha256']
    assert '#![forbid(unsafe_code)]' in (here / 'observer.rs').read_text()

    slices = read_json(here / 'source-slices.json')
    assert len(slices) == 19
    for item in slices:
        lines = frozen[item['path']].decode().splitlines()
        text = '\n'.join(f'{n}: {lines[n-1]}' for n in range(item['start'], item['end'] + 1))
        assert text == item['numbered_text']
    supplemental = read_json(here / 'supplemental-inputs.json')
    with zipfile.ZipFile(here / 'supplemental-inputs.zip') as archive:
        assert len(supplemental['inputs']) == 2
        assert set(archive.namelist()) == {r['path'] for r in supplemental['inputs']}
        for record in supplemental['inputs']:
            checked(archive.read(record['path']), record)
    with zipfile.ZipFile(here / 'owned-documents.zip') as archive:
        assert set(archive.namelist()) == {r['path'] for r in publication['owned_documents']}
        for record in publication['owned_documents']:
            checked(archive.read(record['path']), record)
        report = archive.read('openspec/changes/poc-to-target-cutover/reviews/20261003-native-client.md').decode()
        tasks = archive.read('openspec/changes/native-trap-rust-safety-boundary/tasks.md').decode()
    assert re.findall(r'^\| (NC\d{2}) \|', report, re.M) == [f'NC{i:02}' for i in range(1, 27)]
    assert len(re.findall(r'^- \[ \] ', tasks, re.M)) == 5
    assert not re.search(r'^- \[[xX]\] ', tasks, re.M)

    if args.current:
        navigation = {r['path']: r for r in publication['navigation']}
        for record in baseline['inputs']:
            data = (root / record['path']).read_bytes()
            if record['path'] in navigation:
                nav = navigation[record['path']]
                insertion = nav['insertion'].encode()
                assert data.count(insertion) == 1
                assert nav['anchor'].encode() + insertion in data
                data = data.replace(insertion, b'', 1)
            checked(data, record)
        for record in supplemental['inputs'] + publication['owned_documents']:
            checked((root / record['path']).read_bytes(), record)
        assert all(r['absent_after'] and not Path(r['path']).exists()
                   for r in read_json(here / 'cleanup.json')['paths'])
    print(json.dumps({'clauses': 26, 'frozen_inputs': 174, 'supplemental_inputs': 2,
                      'unique_pass': 54, 'test_commands': 2, 'observer_compile_returncodes': [1, 0, 0],
                      'implementation_tasks_unchecked': 5, 'foreign_tracked_preserved': 34,
                      'mode': 'current' if args.current else 'archived'}, ensure_ascii=False))


if __name__ == '__main__':
    main()
