"""Verify baseline Git inputs and original host logs; never run Rust or grant authority."""
import hashlib
import json
import pathlib
import re
import subprocess
from datetime import datetime

EVIDENCE = pathlib.Path(__file__).resolve().parent
ROOT = EVIDENCE.parents[5]
HEAD = '0694fc2cfc95a65788c031801b1a4e7c557d3f28'


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read(name):
    return json.loads((EVIDENCE / name).read_text())


def baseline(name):
    return subprocess.check_output(['git', 'show', HEAD + ':' + name], cwd=ROOT)


manifest = read('manifest.json')
assert manifest['input_head'] == HEAD
listed = {row['path'] for row in manifest['files']}
actual = {str(p.relative_to(EVIDENCE)) for p in EVIDENCE.rglob('*')
          if p.is_file() and p.name != 'manifest.json'}
assert listed == actual and manifest['file_count'] == len(listed)
for row in manifest['files']:
    data = (EVIDENCE / row['path']).read_bytes()
    assert len(data) == row['bytes'] and digest(data) == row['sha256'], row['path']

index = read('input-index.json')
assert index['input_head'] == HEAD
for row in index['git_blob_references']:
    data = baseline(row['source_path'])
    assert len(data) == row['bytes'] and digest(data) == row['sha256'], row['source_path']
for row in index['preserved_original_documents']:
    data = (EVIDENCE / row['evidence_path']).read_bytes()
    assert data == baseline(row['source_path'])
    assert len(data) == row['bytes'] and digest(data) == row['sha256']
for row in index['source_slices']:
    full = baseline(row['source_path'])
    assert digest(full) == row['full_source_sha256']
    start = full.index(row['start_marker'].encode())
    stop = full.index(row['stop_marker'].encode(), start + len(row['start_marker'].encode()))
    data = (EVIDENCE / row['evidence_path']).read_bytes()
    assert data == full[start:stop]
    assert len(data) == row['bytes'] and digest(data) == row['sha256']

pre = read('runs/pre-run.json')
final = read('runs/final.json')
commands = read('runs/commands.json')
inventory = read('runs/test-inventory.json')
summary = read('test-summary.json')
assert pre['head'] == final['head_before'] == final['head_after'] == HEAD
assert pre['owned_target_initially_exists'] is False
assert final['cleanup']['remove_rc'] == 0 and final['cleanup']['exists_after'] is False
owned = ROOT / 'target/identity-recovery-audit-owned-cargo'
assert str(owned) == pre['owned_target'] == final['cleanup']['target']
assert not owned.exists()
assert pre['source_sha256_before'] == final['source_sha256_before'] == final['source_sha256_after']
for name, expected in final['source_sha256_before'].items():
    assert digest(baseline(name)) == expected, name
for check in pre['checks']:
    assert check['rc'] == 0
    for key in ['stdout', 'stderr']:
        assert (EVIDENCE / 'runs' / check[key + '_file']).read_text() == check[key]
for name in ['pre-post-status.stdout']:
    assert all(line.startswith('?? ') for line in (EVIDENCE / 'runs' / name).read_text().splitlines())
assert len(commands) == len(summary['rows']) == summary['command_count'] == 12
keys = []
ignored_keys = []
last_end = None
for command, row in zip(commands, summary['rows']):
    assert command['id'] == row['id'] and command['rc'] == row['rc'] == 0
    start = datetime.fromisoformat(command['start_utc'])
    end = datetime.fromisoformat(command['end_utc'])
    assert start <= end and (last_end is None or last_end <= start)
    last_end = end
    env = command['env_overrides']
    assert env['CARGO_TARGET_DIR'] == str(owned) and env['RUST_MIN_STACK'] == '67108864'
    assert env['SCRIPTOS_FORMAL_IDENTITY_ELF'] == '<unset>'
    argv = command['argv']
    assert argv[:3] == ['cargo', 'test', '-p'] and '--ignored' not in argv
    package = argv[3]
    target = argv[argv.index('--test') + 1] if '--test' in argv else 'lib'
    assert package == row['package'] and target == row['target']
    if target == 'lib':
        filter_name = argv[argv.index('--lib') + 1]
        expected = inventory['library_filters'][filter_name.removesuffix('::')]
    else:
        filter_name = None
        prefix = 'system_services' if package == 'scriptos-system-services' else package
        expected = inventory['full_integration_targets'][prefix + '_' + target]
    if package == 'shared':
        assert argv[argv.index('--features') + 1] == 'boot-handoff,raw-store-format'
    stdout = (EVIDENCE / 'runs' / command['stdout_file']).read_text()
    stderr = (EVIDENCE / 'runs' / command['stderr_file']).read_text()
    assert 'panicked at' not in stderr
    names = re.findall(r'^test ([\w:]+) \.\.\. ok$', stdout, re.M)
    ignored = re.findall(r'^test ([\w:]+) \.\.\. ignored(?:,.*)?$', stdout, re.M)
    assert names == row['passed_names'] and ignored == row['ignored_names']
    assert command['executed_test_names'] == [command['id'] + '::' + n for n in names]
    assert command['ignored_test_names'] == ignored
    result = re.search(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;', stdout)
    assert result and tuple(map(int, result.groups()[:4])) == (len(names), 0, len(ignored), 0)
    assert [command['summary'][k] for k in ['passed', 'failed', 'ignored', 'measured', 'filtered_out']] == list(map(int, result.groups()))
    expected_passed = {t['name'] for t in expected['tests'] if not t['ignored']}
    expected_ignored = {t['name'] for t in expected['tests'] if t['ignored']}
    assert {n.split('::')[-1] for n in names} == expected_passed
    assert {n.split('::')[-1] for n in ignored} == expected_ignored
    source = baseline(expected['path']).decode()
    for test in expected['tests']:
        assert re.search(r'\bfn\s+' + re.escape(test['name']) + r'\s*\(', source.splitlines()[test['line'] - 1])
        declaration = re.search(r'#\[test\]\s*(#\[ignore[^\n]*\]\s*)?fn\s+' + re.escape(test['name']) + r'\s*\(', source)
        assert declaration and bool(declaration.group(1)) == test['ignored']
    assert filter_name is None or all(filter_name in n for n in names + ignored)
    keys.extend(package + '::' + target + '::' + n for n in names)
    ignored_keys.extend(package + '::' + target + '::' + n for n in ignored)
assert len(keys) == len(set(keys)) == summary['passed_existing_tests'] == summary['unique_passed_existing_tests'] == 76
assert len(ignored_keys) == summary['ignored_existing_tests'] == 1
assert sorted(keys) == summary['passed_test_keys'] and ignored_keys == summary['ignored_test_keys']
assert final['executed_test_count'] == final['unique_executed_test_count'] == 76
assert final['ignored_test_count'] == 1
assert summary['new_tests'] == 0
assert summary['hardware_run'] is summary['cross_build'] is summary['formal_elf_run'] is False
assert 'Identity creation Head CAS snapshots checked: 16' in (EVIDENCE / 'runs/packaging-identity-creation-durable.stderr').read_text()
assert summary['durable_cas_snapshots'] == 16
correction = read('runs/metadata-correction.json')
assert correction['raw_logs_modified'] is correction['cargo_rerun'] is False
for name, expected in correction['raw_log_sha256_unchanged_at_correction'].items():
    assert digest((EVIDENCE / 'runs' / name).read_bytes()) == expected
preservation = read('metadata-environment-preservation.json')
assert preservation['raw_logs_changed'] is False
assert {row['path'] for row in preservation['metadata_files']} == {'runs/pre-run.json', 'runs/commands.json'}
for row in preservation['metadata_files']:
    assert digest((EVIDENCE / row['path']).read_bytes()) == row['derived_sha256']
for name in ['pre-run.json', 'commands.json']:
    value = read('runs/' + name)
    for row in value if isinstance(value, list) else [value]:
        for key in ['runner_environment_redacted', 'inherited_environment_redacted']:
            if key in row:
                assert set(row[key]) <= set(preservation['retained_environment_keys'])
report = (EVIDENCE.parent.parent / '20261003-identity-recovery.md').read_text()
assert re.findall(r'^\| (I\d\d) \|', report, re.M) == ['I' + str(i).zfill(2) for i in range(1, 25)]
print(json.dumps({'verified': True, 'files': len(listed), 'git_blob_references': len(index['git_blob_references']), 'preserved_documents': 2, 'source_slices': 6, 'commands': 12, 'unique_passed_tests': 76, 'ignored_tests': 1, 'clause_rows': 24, 'owned_target_absent': True, 'new_tests': 0, 'hardware_run': False}))
