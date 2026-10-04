import hashlib, json, pathlib, re, sys, tarfile

E = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(__file__).resolve().parents[6]
def sha(data): return hashlib.sha256(data).hexdigest()
manifest = json.loads((E / 'manifest.json').read_text())
blob = (E / 'bundle.tar.gz').read_bytes()
assert len(blob) == manifest['archive']['bytes'] and sha(blob) == manifest['archive']['sha256']
with tarfile.open(E / 'bundle.tar.gz', 'r:gz') as archive:
    records = {r['name']: r for r in manifest['members']}
    names = archive.getnames()
    assert len(records) == len(manifest['members']) == len(names)
    assert len(names) == len(set(names)) and set(names) == set(records)
    def read(name): return archive.extractfile(name).read()
    def data(name): return json.loads(read(name))
    for name in names:
        assert not name.startswith('/') and '..' not in pathlib.PurePosixPath(name).parts
        raw = read(name); record = records[name]
        assert len(raw) == record['bytes'] and sha(raw) == record['sha256'], name
    source = data('vm-observations/source.json')
    assert source['source_count'] == len(source['files']) == 554
    for row in source['files']:
        raw = read('baseline/' + row['path'])
        assert len(raw) == row['bytes'] and sha(raw) == row['sha256']
    scope = data('vm-observations/scope.json')
    assert scope['executions'] == 132 and scope['unique_tests'] == 71
    commands = data('vm-observations/commands.json')
    assert [r['returncode'] for r in commands if r['expected_passed'] is None] == [0, 0, 101, 0]
    union = set(); executions = 0
    for stem, count in [('02-default-vm', 61), ('04-c4-vm', 67), ('08-root-child-observations', 4)]:
        raw = read('vm-observations/' + stem + '.stdout')
        assert f'{count} passed; 0 failed;'.encode() in raw
        tests = re.findall(rb'^test (vm::tests::\S+) \.\.\.', raw, flags=re.M)
        assert len(tests) == len(set(tests)) == count
        union.update(tests); executions += count
        assert next(r for r in commands if r['name'] == stem)['returncode'] == 0
    assert executions == 132 and len(union) == 71
    runs = data('scan/runs.json')
    shim = runs['shim_runs']; real = runs['real_rg_permission_test']['results']
    assert len(shim) == 11 and len(real) == 2
    assert runs['all_shim_expectations_match'] and runs['temporary_workspaces_removed']
    for row in shim + real:
        assert row['started_utc'] and row['ended_utc']
        for kind in ('stdout', 'stderr'):
            name = 'scan/' + row[kind + '_path'].split('/scan/', 1)[1]
            raw = read(name)
            assert len(raw) == row[kind + '_bytes'] and sha(raw) == row[kind + '_sha256']
        if row in real or 'error' in row['rg_mode']:
            assert row['rc'] == 2 and row['stdout_bytes'] == 0
            assert b'rg_status=2' in read('scan/' + row['stderr_path'].split('/scan/', 1)[1])
        else:
            expected = 1 if row['rg_mode'] == 'one-match' and row['name'].endswith('expect-zero') else 0
            assert row['rc'] == expected
    for row in real:
        assert row['fixture']['restored_and_removed']
        assert b'Permission denied' in read('scan/' + row['stderr_path'].split('/scan/', 1)[1])
    first = data('scan/first-attempt-index.json')
    assert first['observed_completed_subprocess_count'] == len(first['records']) == 11
    for row in first['records']:
        assert row['per_process_rc_persisted'] is False
        for kind in ('stdout', 'stderr'):
            record = row[kind]; raw = read('scan/' + record['path'].split('/scan/', 1)[1])
            assert len(raw) == record['bytes'] and sha(raw) == record['sha256']
    assert len(shim) + len(first['records']) + len(real) == 24
    strict = data('validation/strict-summary.json')
    assert len(strict) == 3 and all(r['returncode'] == 0 for r in strict)
    follow = read('audit-documents/openspec/changes/vm-local-table-topology-integrity/followups/20261005-root-binding-preflight.md')
    assert len(re.findall(rb'^- \[ \] R[1-4] ', follow, flags=re.M)) == 4
    assert data('integration/check.json')['files'][0]['matches_tested_baseline']
if '--current' in sys.argv:
    pub = json.loads((E / 'publication.json').read_text())
    for name, record in pub['owned_documents'].items():
        assert sha((ROOT / name).read_bytes()) == record['sha256'], name
    for name, record in pub['navigation'].items():
        text = (ROOT / name).read_text()
        assert all(text.count(r['new']) == 1 for r in record.get('replacements', [])), name
        assert all(text.count(r['text']) == 1 for r in record['insertions']), name
print('Verified member hashes, 554 sources, VM 132/71, four compile attempts, scan 24/13, three strict receipts and four pending follow-up tasks' + (' + current owned documents/navigation' if '--current' in sys.argv else ''))
