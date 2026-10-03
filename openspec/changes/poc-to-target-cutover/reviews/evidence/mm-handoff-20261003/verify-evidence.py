"""Read-only review verifier; never runs Cargo, signs, edits, or removes files."""
import collections, datetime, gzip, hashlib, json, pathlib, re, subprocess

EV = pathlib.Path(__file__).resolve().parent
ROOT = EV.parents[5]
BASE = '1d2d4685bdfa3e247ba9655633e3e24a280a23a6'

def sha(data):
    return hashlib.sha256(data).hexdigest()

def read(path):
    return json.loads((EV / path).read_text())

def blob(path):
    return subprocess.check_output(['git', 'show', BASE + ':' + path], cwd=ROOT)

manifest = read('manifest.json')
assert manifest['baseline_head'] == BASE
expected = manifest['files']
actual_paths = {str(p.relative_to(EV)) for p in EV.rglob('*') if p.is_file() and p.name != 'manifest.json'}
assert actual_paths == set(expected), 'manifest must describe the exact evidence directory'
for path, record in expected.items():
    data = (EV / path).read_bytes()
    assert sha(data) == record['sha256'] and len(data) == record['bytes'], path

inputs = read('baseline-inputs.json')
assert inputs['head'] == BASE
cache = {}
for path, record in inputs['inputs'].items():
    data = blob(path)
    cache[path] = data
    assert sha(data) == record['sha256'] and len(data) == record['bytes'], path
    oid = subprocess.check_output(['git', 'rev-parse', BASE + ':' + path], cwd=ROOT).decode().strip()
    assert oid == record['git_blob']

for record in read('source-slices.json'):
    source = cache[record['source']]
    data = b''.join(source.splitlines(keepends=True)[record['start'] - 1:record['end']])
    assert sha(source) == record['source_sha256']
    assert data == (EV / record['file']).read_bytes() and sha(data) == record['sha256']

copy_map = read('original-copy-map.json')
original_paths = set()
for record in copy_map:
    assert record['original'] not in original_paths
    original_paths.add(record['original'])
    saved = (EV / record['saved']).read_bytes()
    assert sha(saved) == record['saved_sha256']
    raw = gzip.decompress(saved) if record['compression'] == 'gzip' else saved
    assert len(raw) == record['bytes'] and sha(raw) == record['original_sha256']

run_state_count = 0
for path in EV.joinpath('runs').rglob('*run.json'):
    state = json.loads(path.read_text())
    for source, digest in state.get('source_sha256', {}).items():
        assert sha(cache[source]) == digest
    run_state_count += 1
assert run_state_count >= 6

observed = []
command_paths = []
summary = read('actual-tests.json')
for command in summary['commands']:
    path = EV / command['metadata']
    meta = json.loads(path.read_text())
    stdout = (path.parent / meta['stdout_file']).read_bytes()
    compressed = pathlib.Path(str(path.parent / meta['stderr_file']) + '.gz')
    stderr = gzip.decompress(compressed.read_bytes())
    assert sha(stdout) == meta['stdout_sha256'] and sha(stderr) == meta['stderr_sha256']
    assert meta['rc'] == 0 and meta['cwd'] == str(ROOT)
    start = datetime.datetime.fromisoformat(meta['start_utc'].replace('Z', '+00:00'))
    end = datetime.datetime.fromisoformat(meta['end_utc'].replace('Z', '+00:00'))
    assert end >= start and start.tzinfo is not None and end.tzinfo is not None
    argv = meta['argv']
    assert argv[0:4] == ['cargo', 'test', '--locked', '--offline']
    assert '--lib' in argv and argv[-1] == '--test-threads=1'
    package = argv[argv.index('-p') + 1]
    features = argv[argv.index('--features') + 1]
    assert package == command['package'] and features == command['features']
    assert features == ('formal-c3,c4-memory-import' if package == 'sos-kernel' else 'c4-memory-import')
    assert meta['env'] == {'CARGO_TARGET_DIR': str(ROOT / 'target/mm-handoff-audit-owned-cargo'), 'RUST_MIN_STACK': '67108864'}
    query = argv[argv.index('--features') + 2]
    tests = re.findall(r'^test (\S+) \.\.\. (\w+)$', stdout.decode(), re.M)
    results = re.findall(r'^test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;', stdout.decode(), re.M)
    assert len(results) == 1 and results[0][0] == 'ok' and len(tests) > 0
    passed, failed, ignored, measured, filtered = map(int, results[0][1:])
    assert passed == len(tests) == command['test_count'] == command['passed']
    assert failed == ignored == measured == command['failed'] == command['ignored'] == 0
    if '--exact' in argv:
        assert tests == [(query, 'ok')]
    else:
        assert query == 'boot_memory_import::tests::' and len(tests) == 8
        assert all(name.startswith(query) for name, _ in tests)
    assert [name for name, _ in tests] == [record['name'] for record in command['declarations']]
    for (name, status), record in zip(tests, command['declarations']):
        assert status == 'ok'
        source = cache[record['source']]
        assert sha(source) == record['source_sha256']
        lines = source.decode().splitlines()
        declaration = lines[record['line'] - 1].strip()
        assert declaration == record['declaration']
        assert re.match(r'fn ' + re.escape(name.split('::')[-1]) + r'\(', declaration)
        observed.append(name)
    command_paths.append(command['metadata'])

raw_command_paths = []
for path in EV.joinpath('runs').rglob('*.json'):
    value = json.loads(path.read_text())
    if isinstance(value, dict) and all(key in value for key in ['argv', 'rc', 'stdout_file', 'stderr_file']):
        raw_command_paths.append(str(path.relative_to(EV)))
assert set(command_paths) == set(raw_command_paths) and len(command_paths) == len(set(command_paths)) == 20
assert len(observed) == summary['test_executions'] == 27
assert len(set(observed)) == summary['unique_passed'] == 25
assert sorted(set(observed)) == summary['names']
assert sorted(name for name, count in collections.Counter(observed).items() if count > 1) == summary['repeat_names']
assert summary['command_count'] == 20 and summary['failed'] == summary['ignored'] == 0
merged = read('runs/merged-summary.json')
assert merged['combined_command_count'] == 20 and merged['combined_successful_test_executions'] == 27 and merged['combined_unique_passed_tests'] == 25

cleanup = read('cleanup.json')
assert cleanup['initially_absent'] is True and cleanup['final_exists'] is False
assert cleanup['before_kib'] == int((EV / 'cleanup-du-before.txt').read_text().split()[0]) == 967300
assert cleanup['preserved_paths_before'] == cleanup['preserved_paths_after']
assert len(cleanup['preserved_paths_after']) == 16 and all(cleanup['preserved_paths_after'].values())
assert cleanup['owned_target'] == str(ROOT / 'target/mm-handoff-audit-owned-cargo')
assert not pathlib.Path(cleanup['owned_target']).exists()
assert read('runs/pre-run.json')['owned_target_initially_absent'] is True
preparation = read('preparation/initial-tool-result.json')
assert preparation['exit_code'] == 1 and 'AssertionError' in preparation['output']
assert 'no deletion was reached' in preparation['cause']
assert read('root-state.json')['head_after_host_and_before_delivery'] == BASE

delivery = read('delivery-checks.json')
assert delivery['status'] == 'passed'
assert delivery['report_rows'] == 24 and delivery['all_local_links_resolve'] is True
assert delivery['C5_apply_opened'] is False and delivery['implementation_changed'] is False
assert len(delivery['strict_commands']) == 4 and all(record['rc'] == 0 for record in delivery['strict_commands'])
assert delivery['new_proposal_unchecked_tasks'] == {'boot-memory-import-profile-contract': 3, 'mm-import-window-retirement-contract': 3}
assert all(delivery['new_proposals_proposed'].values()) and delivery['scope']['staged_scope_ok'] is True
assert delivery['existing_p1_unchecked_tasks'] == 4
reconciliation = delivery['test_reconciliation']
assert reconciliation['command_count'] == 20 and reconciliation['test_executions'] == 27 and reconciliation['unique_passed'] == 25
assert reconciliation['command_rcs'] == reconciliation['parsed_command_rcs'] == [0] * 20

print(json.dumps({'ok': True, 'manifest_files': len(expected), 'baseline_inputs': len(inputs['inputs']), 'slices': len(read('source-slices.json')), 'preserved_original_files': len(copy_map), 'commands': 20, 'successful_test_executions': 27, 'unique_passed': 25, 'failed': 0, 'ignored': 0, 'owned_cache_removed_kib': cleanup['before_kib'], 'preparation_failure_preserved': True, 'strict_commands': len(delivery['strict_commands']), 'read_only': True}, ensure_ascii=False))
