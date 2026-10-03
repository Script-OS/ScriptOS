#!/usr/bin/env python3
"""Read-only verification of frozen Boot trust audit evidence and Git inputs."""
import datetime
import hashlib
import json
import pathlib
import re
import subprocess

HERE = pathlib.Path(__file__).resolve().parent
ROOT = next(p for p in HERE.parents if (p / 'Cargo.toml').is_file() and (p / 'openspec').is_dir())
BASE = '2706a0d70cdd232656a2a61047bf7146b5dcbdc8'


def read(name):
    return json.loads((HERE / name).read_text())


def digest(data):
    return hashlib.sha256(data).hexdigest()


def git_bytes(path):
    return subprocess.check_output(['git', 'show', BASE + ':' + path], cwd=ROOT)


def utc(value):
    parsed = datetime.datetime.fromisoformat(value)
    assert parsed.utcoffset() == datetime.timedelta(0)
    return parsed


manifest = read('manifest.json')
assert manifest['input_head'] == BASE
actual = sorted(str(p.relative_to(HERE)) for p in HERE.rglob('*') if p.is_file() and p != HERE / 'manifest.json')
assert not any(p.is_symlink() for p in HERE.rglob('*'))
assert actual == sorted(x['path'] for x in manifest['files'])
assert len(actual) == manifest['file_count'] == len(set(actual))
for item in manifest['files']:
    raw = (HERE / item['path']).read_bytes()
    assert len(raw) == item['bytes'] and digest(raw) == item['sha256'], item['path']

refs = read('baseline-refs.json')
assert refs['input_head'] == BASE
sources = {}
for item in refs['files']:
    assert item['path'] not in sources
    raw = git_bytes(item['path'])
    assert len(raw) == item['bytes'] and digest(raw) == item['sha256']
    blob = subprocess.check_output(['git', 'rev-parse', BASE + ':' + item['path']], cwd=ROOT, text=True).strip()
    assert blob == item['blob']
    sources[item['path']] = raw
slices = read('baseline-slices.json')
assert slices['input_head'] == BASE
for item in slices['slices']:
    raw = b''.join(sources[item['source']].splitlines(keepends=True)[item['first_line'] - 1:item['last_line']])
    assert raw == (HERE / item['output']).read_bytes()
    assert len(raw) == item['bytes'] and digest(raw) == item['sha256']
external = read('external-source.json')
assert external['crate'] == 'ed25519-dalek' and external['version'] == '3.0.0'
assert digest((HERE / external['output']).read_bytes()) == external['slice_sha256']
assert b'name = "ed25519-dalek"\nversion = "3.0.0"' in sources['Cargo.lock']
corpus = read('corpus/provenance.json')
assert corpus['input_head'] == BASE
for item in corpus['files']:
    raw = (HERE / item['path']).read_bytes()
    assert len(raw) == item['bytes'] and digest(raw) == item['sha256']
assert read('evidence-boundaries.json')['raw_metadata_preserved']

summary = read('test-summary.json')
pre = read('runs/pre-run.json')
final = read('runs/final.json')
commands = read('runs/commands.json')
assert summary['baseline_head'] == pre['baseline_head'] == final['baseline_head'] == BASE
assert final['head_before'] == final['head_after'] == BASE and final['tracked_status_after'] == ''
assert final['source_sha256_unchanged'] and final['source_sha256_before'] == final['source_sha256_after']
assert pre['source_sha256'] == final['source_sha256_before']
for path, sha in final['source_sha256_before'].items():
    assert digest(sources[path]) == sha
assert pre['command_count'] == summary['command_count'] == len(commands) == 13
assert pre['target_initial_absent'] and pre['tracked_status_before'] == ''
assert pre['host_uname_m'] == summary['host']['uname_m'] == 'arm64'
assert summary['hivebase_candidates']['executed'] is False
observed = []
previous_end = utc(pre['utc'])
for index, row in enumerate(summary['commands'], 1):
    meta = read(f'runs/{index:02}.meta.json')
    assert meta == commands[index - 1]
    assert meta['argv'] == row['argv'] == pre['commands'][index - 1]
    assert row['package'] == meta['argv'][meta['argv'].index('-p') + 1]
    assert meta['rc'] == row['rc'] == 0
    assert meta['env'] == row['env'] == pre['env_allowlist']
    assert set(meta['env']) == {'CARGO_TARGET_DIR', 'RUST_MIN_STACK'}
    assert meta['env']['RUST_MIN_STACK'] == '67108864'
    assert previous_end <= utc(meta['utc_start']) <= utc(meta['utc_end'])
    previous_end = utc(meta['utc_end'])
    for stream in ['stdout', 'stderr']:
        raw = (HERE / 'runs' / meta[stream + '_file']).read_bytes()
        assert digest(raw) == meta[stream + '_sha256'] == row[stream + '_sha256']
        assert row[stream] == 'runs/' + meta[stream + '_file']
    output = (HERE / row['stdout']).read_text()
    tests = re.findall(r'^test (\S+) \.\.\. (ok|FAILED|ignored[^\n]*)$', output, re.M)
    assert tests and [dict(name=n, status=s) for n, s in tests] == meta['actual_tests']
    assert tests == [(x['name'], x['status']) for x in row['observed_tests']]
    result = re.findall(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;', output)
    assert len(result) == 1 and tuple(map(int, result[0])) == (len(tests), 0, 0)
    for item in row['observed_tests']:
        assert item['package'] == row['package'] and item['status'] == 'ok'
        declaration = item['declaration']
        lines = sources[declaration['source']].decode().splitlines()
        assert re.search(r'\bfn\s+' + re.escape(item['name'].split('::')[-1]) + r'\s*\(', lines[declaration['fn_line'] - 1])
        assert lines[declaration['test_attr_line'] - 1].strip() == '#[test]'
        assert 0 < declaration['test_attr_line'] < declaration['fn_line']
        observed.append((item['package'], item['name']))
assert len(observed) == len(set(observed)) == summary['unique_test_count'] == summary['actual_test_count'] == summary['passed'] == 41
assert summary['failed'] == summary['ignored'] == 0
assert {p: sum(x[0] == p for x in observed) for p in set(x[0] for x in observed)} == {'shared': 30, 'packaging': 4, 'sos-kernel': 7}
assert sorted(x['path'] for x in summary['raw_run_files']) == sorted('runs/' + p.name for p in (HERE / 'runs').iterdir())
assert len(summary['raw_run_files']) == summary['raw_run_files_count'] == 54
for item in summary['raw_run_files']:
    raw = (HERE / item['path']).read_bytes()
    assert len(raw) == item['bytes'] and digest(raw) == item['sha256']
cleanup = read('runs/cleanup.json')
assert cleanup['rm_rc'] == cleanup['du_rc'] == 0 and cleanup['after_absent']
assert int(cleanup['du_stdout'].split()[0]) == 1087044
assert cleanup['target'] == pre['target'] == pre['env_allowlist']['CARGO_TARGET_DIR']
assert previous_end <= utc(cleanup['utc_start']) <= utc(cleanup['utc_end'])
assert not pathlib.Path(cleanup['target']).exists()
delivery = read('delivery-checks.json')
assert delivery['report_rows'] == {'count': 24, 'exact_B01_through_B24': True}
assert delivery['proposal']['tasks_unchecked'] == 4 and delivery['proposal']['tasks_checked'] == 0
assert delivery['proposal']['C5_apply_opened'] is False
assert delivery['local_links']['broken'] == []
assert delivery['test_reconciliation']['stdout_result_rows'] == 13
assert delivery['test_reconciliation']['all_declarations_match']
for check in delivery['openspec_strict']:
    assert check['rc'] == 0
    assert utc(check['started_utc']) <= utc(check['finished_utc'])
    assert (HERE / check['stdout_file']).is_file() and (HERE / check['stderr_file']).is_file()
print(json.dumps({'verified': True, 'files': len(actual), 'baseline_files': len(sources), 'commands': 13, 'unique_passed': 41, 'failed': 0, 'ignored': 0, 'hivebase_executed': False}, ensure_ascii=False))
