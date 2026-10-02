"""Verify preserved audit facts; never run Rust or restore namespace authority."""
import hashlib
import json
import pathlib
import re
import subprocess
from datetime import datetime

EVIDENCE = pathlib.Path(__file__).resolve().parent
ROOT = EVIDENCE.parents[5]


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read_json(name):
    return json.loads((EVIDENCE / name).read_text())


def baseline(name):
    return subprocess.check_output(['git', 'show', HEAD + ':' + name], cwd=ROOT)


manifest = read_json('manifest.json')
HEAD = manifest['input_head']
assert HEAD == 'cfb45d76c48f7c13fb74a3d49e68c9b71e065908'
listed = {row['path'] for row in manifest['files']}
actual = {str(p.relative_to(EVIDENCE)) for p in EVIDENCE.rglob('*') if p.is_file() and p.name != 'manifest.json'}
assert listed == actual
assert manifest['file_count'] == len(listed)
for row in manifest['files']:
    data = (EVIDENCE / row['path']).read_bytes()
    assert len(data) == row['bytes'] and digest(data) == row['sha256'], row['path']

index = read_json('input-index.json')
assert index['input_head'] == HEAD
for row in index['sources']:
    data = (EVIDENCE / row['evidence_path']).read_bytes()
    assert data == baseline(row['source_path']), row['source_path']
    assert len(data) == row['bytes'] and digest(data) == row['sha256']
for row in index['task_slices']:
    full = baseline(row['source_path'])
    assert digest(full) == row['full_source_sha256']
    start = full.index(row['start_marker'].encode())
    end = full.index(row['stop_marker'].encode(), start + len(row['start_marker'].encode()))
    data = (EVIDENCE / row['evidence_path']).read_bytes()
    assert data == full[start:end]
    assert len(data) == row['bytes'] and digest(data) == row['sha256']

summary = read_json('test-summary.json')
assert summary['input_head'] == HEAD
keys = []
command_count = 0
previous_end = None
counts = []
for group in summary['groups']:
    commands = read_json(group['commands_path'])
    pre = read_json(group['pre_run_path'])
    final = read_json(group['final_path'])
    directory = pathlib.PurePosixPath(group['commands_path']).parent
    assert len(commands) == group['command_count'] == len(group['rows'])
    assert pre['head'] == final['head_before'] == final['head_after'] == HEAD
    assert pre['owned_target_initially_exists'] is False
    assert final['cleanup']['remove_rc'] == 0 and final['cleanup']['exists_after'] is False
    assert not pathlib.Path(pre['owned_target']).exists()
    assert pre['owned_target'] == group['target'] == final['cleanup']['target']
    assert final['source_sha256_before'] == final['source_sha256_after']
    for name, expected in final['source_sha256_before'].items():
        assert digest(baseline(name)) == expected, name
    for check in pre['checks']:
        assert check['rc'] == 0
        for key in ['stdout', 'stderr']:
            if key in check:
                assert (EVIDENCE / directory / check[key + '_file']).read_text() == check[key]
    count = 0
    for cmd, row in zip(commands, group['rows']):
        command_count += 1
        assert cmd['rc'] == row['rc'] == 0
        begin = datetime.fromisoformat(cmd['start_utc'])
        end = datetime.fromisoformat(cmd['end_utc'])
        assert begin <= end and (previous_end is None or previous_end <= begin)
        previous_end = end
        assert cmd['env']['RUST_MIN_STACK'] == '67108864'
        assert cmd['env']['CARGO_TARGET_DIR'] == pre['owned_target']
        argv = cmd['argv']
        assert argv[:4] == ['cargo', 'test', '-p', 'packaging']
        target = argv[argv.index('--test') + 1] if '--test' in argv else 'lib'
        assert row['target'] == target
        stdout = (EVIDENCE / directory / cmd['stdout_file']).read_text()
        stderr = (EVIDENCE / directory / cmd['stderr_file']).read_text()
        assert row['stdout'] == str(directory / cmd['stdout_file'])
        assert row['stderr'] == str(directory / cmd['stderr_file'])
        assert 'panicked at' not in stderr
        actual_names = re.findall(r'^test ([\w:]+) \.\.\. ok$', stdout, re.M)
        declared_names = cmd.get('tests', cmd.get('test_names'))
        assert actual_names and actual_names == declared_names == row['names']
        result = re.search(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;', stdout)
        assert result and tuple(map(int, result.groups()[:4])) == (len(actual_names), 0, 0, 0)
        cmd_summary = cmd.get('test_summary', cmd.get('summary'))
        assert [cmd_summary[k] for k in ['passed', 'failed', 'ignored', 'measured', 'filtered_out']] == list(map(int, result.groups()))
        source = baseline('crates/packaging/src/native_correspondence.rs' if target == 'lib' else 'crates/packaging/tests/' + target + '.rs').decode()
        start_index = argv.index('--lib') if target == 'lib' else argv.index('--test') + 1
        filter_name = None if argv[start_index + 1] == '--' else argv[start_index + 1]
        for name in actual_names:
            assert re.search(r'#\[test\]\s+fn\s+' + re.escape(name.split('::')[-1]) + r'\s*\(', source), name
            assert filter_name is None or (name == filter_name if '--exact' in argv else filter_name in name)
            keys.append(target + '::' + name)
        count += len(actual_names)
    assert count == group['test_count']
    counts.append(count)
assert counts == [69, 13]
assert command_count == summary['command_count'] == 16
assert len(keys) == len(set(keys)) == summary['existing_test_executions'] == summary['unique_existing_tests'] == 82
assert sorted(keys) == summary['test_keys']
assert summary['duplicate_executions'] == summary['new_test_patches'] == 0
assert summary['hardware_run'] is False and summary['ordinary_namespace_run'] is False
report = (EVIDENCE.parent.parent / '20261003-namespace-identity.md').read_text()
assert re.findall(r'^\| (N\d\d) \|', report, re.M) == ['N' + str(i).zfill(2) for i in range(1, 27)]
print(json.dumps({'verified': True, 'files': len(listed), 'baseline_inputs': len(index['sources']), 'task_slices': len(index['task_slices']), 'commands': command_count, 'unique_existing_tests': len(set(keys)), 'new_tests': 0, 'clause_rows': 26, 'owned_targets_absent': True, 'hardware_run': False}, ensure_ascii=False))
