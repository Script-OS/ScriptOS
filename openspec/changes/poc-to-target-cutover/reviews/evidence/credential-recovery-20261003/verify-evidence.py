"""Read-only baseline/log verification. Does not execute Rust or confer runtime authority."""
import hashlib
import json
import pathlib
import re
import subprocess
from datetime import datetime

EVIDENCE = pathlib.Path(__file__).resolve().parent
ROOT = EVIDENCE.parents[5]
HEAD = 'e20740efc55f5a0ef5e3bed14fcf189632c7a6da'


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read(name):
    return json.loads((EVIDENCE / name).read_text())


def baseline(name):
    return subprocess.check_output(['git', 'show', HEAD + ':' + name], cwd=ROOT)


manifest = read('manifest.json')
assert manifest['input_head'] == HEAD
listed = {r['path'] for r in manifest['files']}
actual = {str(p.relative_to(EVIDENCE)) for p in EVIDENCE.rglob('*')
          if p.is_file() and p.name != 'manifest.json'}
assert listed == actual and len(listed) == manifest['file_count']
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
    a = full.index(row['start_marker'].encode())
    z = full.index(row['stop_marker'].encode(), a + len(row['start_marker']))
    data = (EVIDENCE / row['evidence_path']).read_bytes()
    assert data == full[a:z]
    assert len(data) == row['bytes'] and digest(data) == row['sha256']

pre = read('runs/pre-run.json')
final = read('runs/final.json')
runner_final = read('runs/runner-final.json')
commands = read('runs/commands.json')
summary = read('test-summary.json')
cleanup = read('runs/cleanup.json')
owned = ROOT / 'target/credential-recovery-audit-owned-cargo'
assert pre['head'] == final['head_before'] == final['head_after'] == HEAD
assert runner_final['head_before'] == runner_final['head_after'] == HEAD
assert pre['initial_absent'] is True and not owned.exists()
assert pre['owned_target'] == cleanup['target'] == str(owned)
assert cleanup['rm_rc'] == 0 and cleanup['after_absent'] is True
assert cleanup['rm_argv'] == ['rm', '-rf', str(owned)] and cleanup['du_rc'] == 0
assert cleanup['du_sk_stdout'].split()[0] == '625872'
assert (EVIDENCE / 'runs/cleanup-du.stdout').read_text().strip() == cleanup['du_sk_stdout']
assert pre['tracked_status'] == final['tracked_status_after'] == runner_final['tracked_status_after'] == ''
assert pre['source_sha256'] == final['source_sha256_before'] == final['source_sha256_after']
assert runner_final['source_sha256_before'] == runner_final['source_sha256_after'] == pre['source_sha256']
missing = [name for name, value in pre['source_sha256'].items() if value is None]
assert missing == index['missing_original_runner_source_paths'] == ['crates/shared/src/credential_boot.rs']
for name, expected in pre['source_sha256'].items():
    if expected is not None:
        assert digest(baseline(name)) == expected, name
correction = read('runs/metadata-source-correction.json')
assert correction['head'] == HEAD and correction['missing_path'] == missing[0]
assert correction['missing_path_sha256'] is None
assert digest(baseline(correction['actual_related_source'])) == correction['actual_related_source_sha256']
assert correction['cargo_rerun'] is correction['raw_logs_modified'] is False
assert len(commands) == len(summary['rows']) == summary['commands'] == final['command_count'] == 8
keys = []
ignored_keys = []
last_end = None
for cmd, row in zip(commands, summary['rows']):
    assert cmd['index'] == row['index'] and cmd['rc'] == row['rc'] == 0
    start, end = datetime.fromisoformat(cmd['utc_start']), datetime.fromisoformat(cmd['utc_end'])
    assert start <= end and (last_end is None or last_end <= start)
    last_end = end
    assert cmd['env']['CARGO_TARGET_DIR'] == str(owned)
    assert cmd['env']['RUST_MIN_STACK'] == '67108864'
    assert set(cmd['env']) <= {'CARGO_TARGET_DIR', 'RUST_MIN_STACK', 'CARGO_HOME', 'RUSTUP_HOME', 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS'}
    argv = cmd['argv']
    assert argv[:3] == ['cargo', 'test', '-p'] and '--ignored' not in argv
    package = argv[3]
    target = argv[argv.index('--test') + 1] if '--test' in argv else 'lib'
    assert package == row['package'] and target == row['target']
    if target == 'lib':
        assert argv[argv.index('--lib') + 1] == row['filter']
    if package == 'shared':
        assert argv[argv.index('--features') + 1] == 'boot-handoff,raw-store-format'
    stdout = (EVIDENCE / row['stdout']).read_text()
    stderr = (EVIDENCE / row['stderr']).read_text()
    assert digest(stdout.encode()) == cmd['stdout_sha256']
    assert digest(stderr.encode()) == cmd['stderr_sha256']
    passed = re.findall(r'^test ([\w:]+) \.\.\. ok$', stdout, re.M)
    ignored = re.findall(r'^test ([\w:]+) \.\.\. ignored(?:,.*)?$', stdout, re.M)
    assert passed == row['passed_names'] and ignored == row['ignored_names']
    actual_cases = [{'name': m[0], 'status': m[1]} for m in re.findall(r'^test ([\w:]+) \.\.\. (.+)$', stdout, re.M)]
    assert actual_cases == cmd['actual_test_cases']
    result = re.search(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured;', stdout)
    assert result and tuple(map(int, result.groups())) == (len(passed), 0, len(ignored), 0)
    source = baseline(row['source']).decode()
    declarations = []
    for m in re.finditer(r'#\[test\]\s*((?:#\[[^\n]+\]\s*)*)fn\s+(\w+)\s*\(', source):
        at = source.index('fn ' + m.group(2), m.start())
        declarations.append({'name': m.group(2), 'line': source[:at].count('\n') + 1, 'ignored': '#[ignore' in m.group(1)})
    assert declarations == row['declarations']
    assert {n.split('::')[-1] for n in passed} == {d['name'] for d in declarations if not d['ignored']}
    assert {n.split('::')[-1] for n in ignored} == {d['name'] for d in declarations if d['ignored']}
    assert row['filter'] is None or all(row['filter'] in n for n in passed + ignored)
    keys.extend(package + '::' + target + '::' + n for n in passed)
    ignored_keys.extend(package + '::' + target + '::' + n for n in ignored)
assert len(keys) == len(set(keys)) == summary['passed_unique_existing_tests'] == final['passed'] == 34
assert sorted(keys) == summary['passed_test_keys']
assert len(ignored_keys) == summary['ignored_existing_tests'] == final['ignored'] == 1
assert ignored_keys == summary['ignored_test_keys']
assert final['failed'] == 0 and final['all_command_rc_zero'] is True
assert 'Credential enrollment Head CAS snapshots checked: 64' in (EVIDENCE / 'runs/07.stderr').read_text()
assert summary['durable_cas_snapshots'] == 64 and summary['new_tests'] == 0
assert summary['hardware_run'] is summary['cross_build'] is summary['formal_elf_run'] is False
report = (EVIDENCE.parent.parent / '20261003-credential-recovery.md').read_text()
assert re.findall(r'^\| (C\d\d) \|', report, re.M) == ['C' + str(i).zfill(2) for i in range(1, 25)]
print(json.dumps({'verified': True, 'files': len(listed), 'git_input_references': len(index['git_blob_references']), 'commands': 8, 'passed_unique_existing_tests': 34, 'ignored_tests': 1, 'durable_cas_snapshots': 64, 'clause_rows': 24, 'owned_target_absent': True, 'new_tests': 0, 'hardware_run': False}))
