import hashlib, json, pathlib, re, sys, tarfile, zipfile

E = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(__file__).resolve().parents[6]
def sha(raw): return hashlib.sha256(raw).hexdigest()
m = json.loads((E / 'manifest.json').read_text())
blob = (E / 'bundle.tar.gz').read_bytes()
assert len(blob) == m['archive']['bytes'] and sha(blob) == m['archive']['sha256']
with tarfile.open(E / 'bundle.tar.gz', 'r:gz') as a:
    records = {r['name']: r for r in m['members']}; names = a.getnames()
    assert len(records) == len(m['members']) == len(names) == len(set(names))
    assert set(names) == set(records)
    def read(name): return a.extractfile(name).read()
    def data(name): return json.loads(read(name))
    for name in names:
        assert not name.startswith('/') and '..' not in pathlib.PurePosixPath(name).parts
        raw = read(name); r = records[name]
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256'], name
    source = data('bulk-observations/source.json')
    assert source['source_count'] == len(source['files']) == 554
    for r in source['files']:
        raw = read('baseline/' + r['path'])
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    extra = data('bulk-observations/additional-fixture-inputs.json')
    rows = extra['missing_inputs'] + [extra['c4_missing_catalog']]
    assert len(rows) == 11
    for r in rows:
        raw = read('additional-inputs/' + r['path'])
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    commands = data('bulk-observations/commands.json')
    assert [r['returncode'] for r in commands if r['expected_passed'] is None] == [101, 0, 101, 0, 0, 0]
    tests = []
    for r in commands:
        if r['expected_passed'] is None: continue
        raw = read('bulk-observations/' + r['name'] + '.stdout')
        count = r['expected_passed']
        assert r['returncode'] == 0 and f'{count} passed; 0 failed;'.encode() in raw
        observed = re.findall(rb'^test (\S+) \.\.\. ok$', raw, flags=re.M)
        assert len(observed) == count and [t.decode() for t in observed] == r['passed_tests']
        tests.extend(observed)
    assert len(tests) == 49 and len(set(tests)) == 36
    scope = data('bulk-observations/scope.json')
    assert scope['test_executions'] == 49 and scope['unique_tests'] == 36
    metadata = data('scan/metadata.json')
    for r in metadata['frozen_inputs']:
        raw = read('scan/' + r['path'])
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    reference = metadata['old_gate_bundle_reference']
    old_blob = (ROOT / reference['path']).read_bytes()
    assert len(old_blob) == reference['bytes'] and sha(old_blob) == reference['sha256']
    old_manifest = read('scan/inputs/old-gate-manifest.json')
    assert len(old_manifest) == reference['manifest_bytes'] and sha(old_manifest) == reference['manifest_sha256']
    old_records = json.loads(old_manifest)['members']
    with zipfile.ZipFile(ROOT / reference['path']) as z:
        assert len(z.namelist()) == len(set(z.namelist())) == len(old_records) == 724
        assert set(z.namelist()) == set(old_records)
        for name, r in old_records.items():
            raw = z.read(name)
            assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    assert metadata['replay_file_counts']['historical_eligible_inputs'] == 156
    assert metadata['replay_file_counts']['current_eligible_inputs'] == 453
    runs = data('scan/runs.json')['runs']; assert len(runs) == 10
    expected = {'replay-historical-default': 0, 'replay-historical-details': 0,
        'replay-current-default': 1, 'replay-current-details': 1,
        'fixture-positive-default': 0, 'fixture-positive-details': 0,
        'fixture-positive-expect-zero': 1, 'fixture-changed-boundary-details': 0,
        'fixture-rg-error': 2, 'fixture-awk-error': 2}
    for r in runs:
        assert r['returncode'] == expected[r['name']] and r['started_utc'] and r['finished_utc']
        for kind in ('stdout', 'stderr'):
            raw = read('scan/' + r[kind + '_file'])
            assert len(raw) == r[kind + '_bytes'] and sha(raw) == r[kind + '_sha256']
    rg = read('scan/fixture-rg-error.stdout'); awk = read('scan/fixture-awk-error.stdout')
    assert len(rg) == 0 and len(awk) == 112
    assert b'legacy_syscall' in awk and b'architecture debt is zero' not in awk
    assert b'pid_message_ipc' not in awk
    for stem, pid, raw in [('replay-historical', 800, 610), ('replay-current', 808, 624)]:
        text = read('scan/' + stem + '-default.stdout').decode()
        assert re.search(r'^pid_message_ipc\s+' + r'current=' + str(pid) + r'\s+limit=800\s+', text, flags=re.M)
        assert re.search(r'^raw_hpa_gpa\s+' + r'current=' + str(raw) + r'\s+limit=610\s+', text, flags=re.M)
    strict = data('validation/strict-summary.json')
    assert len(strict) == 3 and all(r['returncode'] == 0 for r in strict)
    corrected = read('audit-documents/openspec/changes/architecture-debt-observation-scope/evidence/20261005-observation-scope.md')
    assert b'112 bytes' in corrected and b'The injected-failure invocations write no stdout' not in corrected
if '--current' in sys.argv:
    pub = json.loads((E / 'publication.json').read_text())
    for path, r in pub['owned_documents'].items():
        assert sha((ROOT / path).read_bytes()) == r['sha256'], path
    for path, nav in pub['navigation'].items():
        text = (ROOT / path).read_text()
        assert all(text.count(r['new']) == 1 for r in nav.get('replacements', [])), path
        assert all(text.count(r['text']) == 1 for r in nav['insertions']), path
print('Verified hashes, 565 bulk inputs, host 49/36, six compile attempts, referenced 724-member/609-input old archive, 10 checker runs, three strict and receipt correction' + (' + current owned documents/navigation' if '--current' in sys.argv else ''))
