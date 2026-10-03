#!/usr/bin/env python3
"""只读核对冻结的审计证据；不构建、签名、修改或清理。"""
import datetime
import hashlib
import json
import pathlib
import re
import subprocess
import tomllib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(subprocess.check_output(
    ['git', 'rev-parse', '--show-toplevel'], cwd=HERE, text=True).strip())
BASE = '2905e7d0ccf6cfc042fdf8ad04ce417e8e52c6b0'


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read(path):
    return json.loads((HERE / path).read_text())


def utc(value):
    return datetime.datetime.fromisoformat(value.replace('Z', '+00:00'))


def parsed(path):
    output = (HERE / path).read_text()
    tests = re.findall(r'^test (\S+) \.\.\. (ok|FAILED|ignored[^\n]*)$', output, re.M)
    results = re.findall(r'^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;', output, re.M)
    assert tests and all(status == 'ok' for _, status in tests), path
    assert len(results) == 1 and tuple(map(int, results[0])) == (len(tests), 0, 0), path
    return tests


manifest = read('manifest.json')
actual = sorted(p.relative_to(HERE).as_posix() for p in HERE.rglob('*')
                if p.is_file() and p.name != 'manifest.json')
assert actual == sorted(row['path'] for row in manifest['files'])
assert len(actual) == manifest['files_count']
for row in manifest['files']:
    data = (HERE / row['path']).read_bytes()
    assert len(data) == row['bytes'] and sha(data) == row['sha256'], row['path']

inputs = read('baseline-inputs.json')
assert inputs['baseline'] == BASE and inputs['count'] == len(inputs['inputs']) == 81
sources = {}
for row in inputs['inputs']:
    ref = BASE + ':' + row['path']
    blob = subprocess.check_output(['git', 'show', ref], cwd=ROOT)
    identity = subprocess.check_output(['git', 'rev-parse', ref], cwd=ROOT, text=True).strip()
    assert identity == row['git_blob'] and len(blob) == row['bytes'] and sha(blob) == row['sha256']
    sources[row['path']] = blob
slices = read('source-slices.json')
assert len(slices) == 9
for row in slices:
    expected = b''.join(sources[row['source']].splitlines(keepends=True)[row['start'] - 1:row['end']])
    assert (HERE / row['path']).read_bytes() == expected and sha(expected) == row['sha256']
copies = read('copy-inventory.json')
assert copies['copy_count'] == len(copies['files']) == 58
for row in copies['files']:
    blob = (HERE / row['path']).read_bytes()
    assert len(blob) == row['bytes'] and sha(blob) == row['sha256']

old = (HERE / 'fixture/boot_resident_gateway.rs.baseline').read_bytes()
new = (HERE / 'fixture/boot_resident_gateway.overlay.rs').read_bytes()
assert old == sources['crates/sos-kernel/src/boot_resident_gateway.rs']
patch = (HERE / 'observation/boot-resident-observation-tests.diff').read_text().splitlines(keepends=True)
# Different diff algorithms may anchor identical closing braces differently. Apply the
# retained unified hunks in memory and compare exact resulting bytes, not diff presentation.
old_lines = old.decode().splitlines(keepends=True)
rebuilt, cursor, index = [], 0, 2
while index < len(patch):
    hunk = re.fullmatch(r'@@ -(\d+),(\d+) \+(\d+),(\d+) @@\n', patch[index])
    assert hunk, patch[index]
    start, old_count, new_start, new_count = map(int, hunk.groups())
    assert start - 1 >= cursor
    rebuilt.extend(old_lines[cursor:start - 1])
    cursor = start - 1
    assert len(rebuilt) == new_start - 1
    consumed = added = 0
    index += 1
    while index < len(patch) and not patch[index].startswith('@@ '):
        sign, payload = patch[index][0], patch[index][1:]
        assert sign in ' +-'
        if sign in ' -':
            assert old_lines[cursor] == payload
            cursor += 1
            consumed += 1
        if sign in ' +':
            rebuilt.append(payload)
            added += 1
        index += 1
    assert consumed == old_count and added == new_count
rebuilt.extend(old_lines[cursor:])
assert ''.join(rebuilt).encode() == new
provenance = read('fixture/source-provenance.json')
assert provenance['baseline_gateway_sha256'] == sha(old)
assert provenance['overlay_gateway_sha256'] == sha(new)
assert len(provenance['unchanged_kernel_files']) == 53
for row in provenance['unchanged_kernel_files'] + provenance['machine_symlinks']:
    assert sha(sources[row['path']]) == row['sha256']
assert provenance['kernel_manifest_matches_baseline'] and not provenance['lock_matches_baseline']
# Kernel-only offline workspace prunes unused packages; every retained entry must be exact.
lock = (HERE / 'fixture/Cargo.lock').read_bytes()
package_key = lambda row: (row['name'], row['version'], row.get('source', ''))
base_packages = {package_key(row): row for row in tomllib.loads(sources['Cargo.lock'].decode())['package']}
overlay_packages = {package_key(row): row for row in tomllib.loads(lock.decode())['package']}
assert overlay_packages and all(key in base_packages and row == base_packages[key]
                                for key, row in overlay_packages.items())
lock_proof = read('fixture/lock-subset.json')
assert lock_proof['baseline_sha256'] == sha(sources['Cargo.lock']) and lock_proof['overlay_sha256'] == sha(lock)
assert lock_proof['baseline_packages'] == len(base_packages) and lock_proof['overlay_packages'] == len(overlay_packages)
assert lock_proof['retained_package_entries_identical']
assert sha((HERE / 'fixture/Cargo.toml').read_bytes()) == provenance['root_manifest_sha256']

summary = read('test-summary.json')
assert summary['baseline_head'] == BASE
metadata = [read('runs/' + name) for name in ('01.json', '02.json')]
metadata += [read('runs/authority-exact/' + f'{n:02}.json') for n in range(1, 9)]
paths = ['runs/01.stdout', 'runs/02.stdout'] + [f'runs/authority-exact/{n:02}.stdout' for n in range(1, 9)]
assert len(summary['baseline_commands']) == len(metadata) == 10
observed = []
for row, meta, path in zip(summary['baseline_commands'], metadata, paths):
    assert row['argv'] == meta['argv'] and row['rc'] == meta['rc'] == 0
    assert utc(row['start_utc']) == utc(meta['start_utc']) <= utc(meta['end_utc']) == utc(row['end_utc'])
    assert meta['env']['RUST_MIN_STACK'] == '67108864'
    assert meta['env']['CARGO_TARGET_DIR'] == str(ROOT / 'target/boot-resident-audit-owned-cargo')
    assert meta['argv'][meta['argv'].index('--features') + 1] == 'formal-c3,c4-memory-import'
    tests = parsed(path)
    assert tests == [(item['name'], item['result']) for item in row['tests']]
    for stream in ('stdout', 'stderr'):
        blob = (HERE / str(pathlib.Path(path).parent / meta[stream + '_file'])).read_bytes()
        assert sha(blob) == meta[stream + '_sha256']
    observed.extend(name for name, _ in tests)
assert len(observed) == len(set(observed)) == 25
for prefix in ('runs', 'runs/authority-exact'):
    pre, post = read(prefix + '/pre-run.json'), read(prefix + '/post-run.json')
    assert pre['head'] == post['head'] == BASE and not post['tracked_status']
    assert pre['source_sha256'] == post['source_sha256']
    for source, digest in pre['source_sha256'].items():
        assert sha(sources[source]) == digest
assert read('runs/pre-run.json')['target_absent'] is True

experiments = summary['experiments']
assert [row['label'] for row in experiments] == ['default', 'formal-c4-failed-compile', 'formal-c4-retry1']
experimental_names = []
for row, label in zip(experiments, ('default', 'formal-c4', 'formal-c4-retry1')):
    path = 'observation/' + label + '.stdout'
    meta_name = 'boot-resident-observation-run-meta.txt' if label == 'default' else label + '-run-meta.txt'
    meta = dict(line.split('=', 1) for line in (HERE / 'observation' / meta_name).read_text().splitlines() if '=' in line)
    assert row['rc'] == int(meta['exit_code'])
    assert utc(row['start_utc']) == utc(meta['started_utc']) <= utc(meta['finished_utc']) == utc(row['end_utc'])
    for stream in ('stdout', 'stderr'):
        blob = (HERE / 'observation' / (label + '.' + stream)).read_bytes()
        assert sha(blob) == row[stream + '_sha256'] == meta[stream + '_sha256']
        assert len(blob) == int(meta[stream + '_bytes'])
    command = meta.get('argv', meta.get('command'))
    assert command == row['command'] and '--test-threads=1' in command
    if label == 'default':
        assert '--no-default-features' in command and meta['CARGO_TARGET_DIR'] == str(ROOT / 'target')
    else:
        assert '--features formal-c3,c4-memory-import' in command
        assert meta['CARGO_TARGET_DIR'] == str(ROOT / 'target/boot-resident-audit-owned-cargo')
        assert meta['RUST_MIN_STACK'] == '67108864'
    if label == 'formal-c4':
        assert row['rc'] == 101 and not (HERE / path).read_bytes() and row['tests'] == []
        assert "couldn't read" in (HERE / 'observation/formal-c4.stderr').read_text()
    else:
        assert row['rc'] == 0
        tests = parsed(path)
        assert len(tests) == 2 and tests == [(item['name'], item['result']) for item in row['tests']]
        experimental_names.extend(name for name, _ in tests)
assert len(experimental_names) == 4 and len(set(experimental_names)) == 2
assert len(set(observed + experimental_names)) == 27
assert len(summary['test_declarations']) == 29
for item in summary['test_declarations']:
    assert item['package'] == 'sos-kernel' and item['result'] == 'ok'
    content = sources[item['source_file']] if item['source_kind'] == 'checkout-baseline' else new
    if item['source_kind'] != 'checkout-baseline':
        assert item['source_file'] == 'fixture/boot_resident_gateway.overlay.rs'
        assert item['append_patch'] == 'observation/boot-resident-observation-tests.diff'
    lines = content.decode().splitlines()
    line = item['decl_line']
    assert re.search(r'\bfn\s+' + re.escape(item['name'].split('::')[-1]) + r'\s*\(', lines[line - 1])
    assert '#[test]' in '\n'.join(lines[max(0, line - 6):line - 1])
assert summary['totals'] == dict(baseline_commands=10, baseline_unique_passed=25,
                                experimental_successful_executions=4,
                                initial_formal_c4_failed_compile_tests_executed=0,
                                unique_tests_across_configurations=27,
                                successful_test_executions_total=29)
correction = read('derived-metadata-correction.json')
assert sha((HERE / 'test-summary.initial.json').read_bytes()) == correction['before_sha256']
assert sha((HERE / 'test-summary.json').read_bytes()) == correction['after_sha256']
assert correction['rows_corrected'] == 4 and not correction['raw_logs_modified']
cleanup = read('cleanup.json')
assert cleanup['c4_fixture_preserved'] and all(cleanup['original_untracked_preserved'].values())
assert cleanup['default_target_retained'] and len(cleanup['removed']) == 2
assert [row['removed_kib'] for row in cleanup['removed']] == [1192124, 9700]
for row in cleanup['removed']:
    assert row['du_rc'] == 0 and row['after_absent'] and not pathlib.Path(row['path']).exists()
    assert utc(row['started_utc']) <= utc(row['finished_utc'])
report = (ROOT / 'openspec/changes/poc-to-target-cutover/reviews/20261003-boot-resident.md').read_text()
assert re.findall(r'^\| (R\d\d) \|', report, re.M) == [f'R{i:02}' for i in range(1, 23)]
tasks = (ROOT / 'openspec/changes/boot-precontent-backing-cleanup/tasks.md').read_text()
assert len(re.findall(r'^- \[ \]', tasks, re.M)) == 4 and not re.search(r'^- \[[xX]\]', tasks, re.M)
for check in read('delivery/openspec-strict.json'):
    assert check['rc'] == 0 and utc(check['started_utc']) <= utc(check['finished_utc'])
    assert (HERE / check['stdout_file']).is_file() and (HERE / check['stderr_file']).is_file()
delivery = read('delivery-checks.json')
assert delivery['report_rows'] == dict(count=22, exact_R01_through_R22=True)
assert delivery['proposal']['tasks_unchecked'] == 4 and delivery['proposal']['tasks_checked'] == 0
assert delivery['proposal']['proposed_unapplied'] and not delivery['proposal']['C5_apply_opened']
assert not delivery['scope']['C5_apply_opened'] and delivery['local_links']['broken'] == []
print(json.dumps(dict(verified=True, evidence_files=len(actual), baseline_inputs=81,
                     source_slices=9, commands=13, successful_commands=12,
                     compile_setup_failure=1, unique_passed=27,
                     passed_executions=29, assertion_failures=0, ignored=0,
                     hs_guest_executed=False), ensure_ascii=False))
