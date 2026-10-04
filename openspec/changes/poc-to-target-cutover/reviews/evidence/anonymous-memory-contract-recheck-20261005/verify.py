import hashlib, io, json, pathlib, re, tarfile, zipfile

E = pathlib.Path(__file__).resolve().parent
def sha(b): return hashlib.sha256(b).hexdigest()
manifest = json.loads((E / 'manifest.json').read_text())
archive = (E / manifest['archive']['file']).read_bytes()
assert len(archive) == manifest['archive']['bytes'] and sha(archive) == manifest['archive']['sha256']
with tarfile.open(fileobj=io.BytesIO(archive), mode='r:gz') as tar:
    entries = tar.getmembers()
    assert len(entries) == manifest['archive']['members'] == len(manifest['files'])
    assert len({x.name for x in entries}) == len(entries)
    assert all(x.isfile() and not pathlib.PurePosixPath(x.name).is_absolute() and '..' not in pathlib.PurePosixPath(x.name).parts for x in entries)
    files = {x.name: tar.extractfile(x).read() for x in entries}
assert set(files) == {x['path'] for x in manifest['files']}
for row in manifest['files']:
    b = files[row['path']]
    assert len(b) == row['bytes'] and sha(b) == row['sha256'], row['path']
def read(p): return json.loads(files[p])
inventory = read('inventory.json')
source = read('publication/source.json')
summary = read('publication/summary.json')
assert len(source['files']) == len(inventory['source_rows']) == source['source_count'] == 570
assert len({x['path'] for x in source['files']}) == 570
for row in source['files'] + inventory['changed_snapshot_records']:
    b = files[row['file']]
    assert len(b) == row['bytes'] and sha(b) == row['sha256']
records = inventory['source_rows'] + inventory['changed_snapshot_records']
assert len(records) == len({(x['snapshot'], x['path']) for x in records}) == 580
assert len({(x['revision'], x['path']) for x in records}) == 578
assert len(inventory['R1_R4_owner_lines']) == 4
target = read('target-check/summary.json')['target_input']
assert sha(files['target-check/scriptos-rv64.json']) == target['sha256']
host = read('host/observations/execution.json')
assert len(host['commands']) == len(host['test_runs']) == 5
for command in host['commands'] + host['test_runs']:
    assert command['returncode'] == 0 and command['started_utc'] and command['finished_utc']
    for phase in ['before', 'after']:
        check = command['source_hash_check_' + phase]
        assert check['count'] == 570 and check['ok'] and not check['bad_paths']
    for stream in ['stdout', 'stderr']:
        assert 'host/observations/' + command[stream + '_file'] in files
identities = []
for run in host['test_runs']:
    text = files['host/observations/' + run['stdout_file']].decode()
    parsed = re.findall(r'^test (.*?) \.\.\. (ok|FAILED|ignored)\s*$', text, re.M)
    parsed = [(n.removesuffix(' - should panic'), s) for n, s in parsed]
    assert parsed == [(x['name'], x['status']) for x in run['records']], run['name']
    assert all(s == 'ok' for n, s in parsed)
    totals = re.findall(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;', text)
    assert len(totals) == 1 and tuple(map(int, totals[0])) == (len(parsed), 0, 0)
    package, target_name = ('shared', 'lib') if run['name'].startswith('02-') else ('scriptos-system-services', 'scriptos-pm') if run['name'].startswith('05-') else ('scriptos-system-services', 'lib') if run['name'].startswith('04-') else ('runtime-native', 'lib')
    identities += [(package, target_name, n) for n, s in parsed]
stored = [(x['package'], x['target'], x['name']) for x in host['test_identities']]
assert identities == stored
assert len(identities) == 302 and len(set(identities)) == 287
old = {(x['package'], x['target'], x['name']) for x in summary['historic_host54']['identities']}
assert len(old) == 54 and old <= set(identities)
target_commands = read('target-check/commands.json')
fixture_labels = {'raw-safe', 'anonymous-safe', 'raw-legal', 'pure-constructor'}
compile_commands = [x for x in target_commands if x['label'] in fixture_labels]
assert len(compile_commands) == 4
assert all(x['returncode'] == 0 for x in target_commands if x['label'] not in fixture_labels)
assert {x['label']: x['returncode'] for x in compile_commands} == {'raw-safe': 101, 'anonymous-safe': 101, 'raw-legal': 0, 'pure-constructor': 0}
for command in compile_commands:
    assert command['started_utc'] and command['finished_utc']
    label = command['label']; errors = []
    for line in files['target-check/' + label + '.stdout'].decode().splitlines():
        try: obj = json.loads(line)
        except ValueError: continue
        if obj.get('reason') == 'compiler-message' and obj.get('message', {}).get('level') == 'error': errors.append(obj['message'])
    if label in ['raw-safe', 'anonymous-safe']:
        assert len(errors) == 1 and errors[0]['code']['code'] == 'E0133'
        spans = [s for s in errors[0]['spans'] if s['is_primary']]
        assert len(spans) == 1 and spans[0]['file_name'] == label + '/src/lib.rs'
        assert spans[0]['line_start'] == (5 if label == 'raw-safe' else 22)
    else: assert not errors
assert b'#![forbid(unsafe_code)]' in files['target-check/pure-constructor/src/lib.rs']
builds = read('formal-callers/commands.json')
assert len(builds) == 2 and all(c['returncode'] == 0 and c['started_utc'] and c['finished_utc'] for c in builds)
artifacts = read('formal-callers/artifacts.json')['artifacts']
assert len(artifacts) == 2
for row in artifacts:
    b = files['formal-callers/' + row['file']]
    assert len(b) == row['bytes'] and sha(b) == row['sha256']
    assert b[:6] == b'\x7fELF\x02\x01' and int.from_bytes(b[18:20], 'little') == 243
owner = read('reading/owner-source-reconciliation.json')
owner_bytes = files['reading/owner.zip']
assert len(owner_bytes) == owner['zip_bytes'] == 51493 and sha(owner_bytes) == owner['zip_sha256']
assert owner['declared_inputs'] == 489 and owner['repository_inputs'] == 486 and owner['fixture_inputs'] == 3
assert not owner['mismatches'] and all(x['matched'] for x in owner['checks'])
with zipfile.ZipFile(io.BytesIO(owner_bytes)) as z:
    assert len(z.namelist()) == 30 and z.testzip() is None
result = {'status': 'PASS', 'archive_members': len(files), 'source_files': 570, 'repository_with_target_spec': 571,
          'snapshot_labels': 580, 'revision_path_pairs': 578, 'host_executions': 302, 'host_unique': 287,
          'historic_host54_covered': 54, 'compile_cases': 4, 'linked_rv64_elfs': 2, 'owner_zip_members': 30}
print(json.dumps(result, ensure_ascii=False))
