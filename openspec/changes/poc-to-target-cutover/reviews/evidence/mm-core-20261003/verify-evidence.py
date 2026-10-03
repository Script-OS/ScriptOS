#!/usr/bin/env python3
"""Read-only historical evidence verification; requires retained baseline Git objects.

Does not execute Cargo, reproduce diagnostics, edit files, or remove build caches.
The manifest checks saved bytes; recorded observations remain historical evidence.
Current source may evolve after this audit and is deliberately not equated to baseline.
"""
from pathlib import Path
from datetime import datetime
import gzip
import hashlib
import json
import re
import subprocess

E = Path(__file__).resolve().parent
R = E.parents[5]


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read_json(name):
    return json.loads((E / name).read_bytes())


def utc(value):
    parsed = datetime.fromisoformat(value.replace('Z', '+00:00'))
    require(parsed.utcoffset().total_seconds() == 0, 'non-UTC timestamp')
    return parsed


manifest = read_json('manifest.json')
entries = manifest['files']
paths = [item['path'] for item in entries]
actual = sorted(p.relative_to(E).as_posix() for p in E.rglob('*')
                if p.is_file() and p != E / 'manifest.json')
require(len(paths) == len(set(paths)) == manifest['files_count'], 'manifest count')
require(sorted(paths) == actual, 'manifest exact file set')
for item in entries:
    data = (E / item['path']).read_bytes()
    require(len(data) == item['bytes'] and sha(data) == item['sha256'], item['path'])

baseline = read_json('baseline-inputs.json')
require(baseline['head'] == manifest['baseline'], 'baseline agreement')
inputs = baseline['inputs']
requests = [baseline['head'] + ':' + path for path in inputs]
result = subprocess.run(['git', 'cat-file', '--batch'], cwd=R,
                        input=('\n'.join(requests) + '\n').encode(), capture_output=True)
require(result.returncode == 0, 'baseline Git objects unavailable')
raw, offset, sources = result.stdout, 0, {}
for path, recorded in inputs.items():
    end = raw.index(b'\n', offset)
    header = raw[offset:end].decode().split()
    require(len(header) == 3 and header[1] == 'blob', path + ' blob')
    size = int(header[2])
    data = raw[end + 1:end + 1 + size]
    offset = end + 2 + size
    require(header[0] == recorded['git_blob'], path + ' Git identity')
    require(len(data) == recorded['bytes'] and sha(data) == recorded['sha256'], path)
    sources[path] = data
require(offset == len(raw), 'Git batch consumption')
for item in read_json('source-slices.json'):
    data = sources[item['source']]
    expected = b''.join(data.splitlines(keepends=True)[item['start'] - 1:item['end']])
    saved = (E / item['file']).read_bytes()
    require(sha(data) == item['source_sha256'], 'slice source')
    require(saved == expected and sha(saved) == item['sha256'], item['file'])

copies = read_json('original-copy-map.json')
require(len(copies) == 22, 'raw input count')
require({x['saved'] for x in copies} ==
        {p.relative_to(E).as_posix() for p in (E / 'runs').iterdir()}, 'raw input file set')
originals = {}
for item in copies:
    saved = (E / item['saved']).read_bytes()
    require(sha(saved) == item['saved_sha256'], item['saved'])
    data = gzip.decompress(saved) if item['compression'] == 'gzip' else saved
    require(len(data) == item['bytes'] and sha(data) == item['original_sha256'], item['original'])
    originals[item['original']] = data

pre, post = read_json('runs/pre-run.json'), read_json('runs/post-run.json')
before, after = pre['source_sha256_before'], post['source_sha256_after']
require(before.keys() == after.keys(), 'input pre/post set')
for path, recorded in after.items():
    if path.startswith('target/os-review-20261003/mm-core-harness/'):
        saved = (E / 'harness' / path.split('mm-core-harness/', 1)[1]).read_bytes()
    else:
        saved = sources[path]
    require(sha(saved) == recorded, 'recorded post input ' + path)
    require(before[path] == recorded or
            (path.endswith('mm-core-harness/Cargo.lock') and before[path] is None), 'input changed ' + path)
require(pre['target_absent'] and post['root_lock_unchanged'], 'initial state')

summary, derived = read_json('runs/run-summary.json'), read_json('actual-tests.json')
require(summary['command_count'] == derived['command_count'] == 5, 'command count')
require(len(summary['commands']) == len(derived['commands']) == 5, 'command records')
expected_counts = [0, 14, 0, 0, 1]
all_names, all_observations, previous_end = [], [], utc(pre['utc'])
for number in range(1, 6):
    meta = read_json('runs/%02d.json' % number)
    recorded, item = summary['commands'][number - 1], derived['commands'][number - 1]
    require(meta['number'] == number and meta['rc'] == recorded['rc'] == 0, 'command RC')
    require(meta['argv'] == recorded['argv'] and meta['cwd'] == str(R), 'command argv/cwd')
    require(meta['env'] == {k: pre['environment_allowlist'][k]
                           for k in ['CARGO_TARGET_DIR', 'RUST_MIN_STACK']}, 'command environment')
    start, end = utc(meta['start_utc']), utc(meta['end_utc'])
    require(previous_end <= start <= end, 'command ordering')
    previous_end = end
    stdout, stderr = originals[meta['stdout_file']], originals[meta['stderr_file']]
    require(sha(stdout) == meta['stdout_sha256'] and sha(stderr) == meta['stderr_sha256'], 'command raw hash')
    text = stdout.decode()
    names = re.findall(r'^test (\S+) \.\.\. ok$', text, re.M)
    observations = [json.loads(line) for line in text.splitlines() if line.startswith('{')]
    require(len(names) == item['test_count'] == expected_counts[number - 1], 'test count')
    require(names == [x['name'] for x in recorded['tests']], 'raw test names')
    require(observations == item['observations'] == recorded['observations'], 'raw observations')
    require(names == [x['name'] for x in item['declarations']], 'declaration set')
    for declaration in item['declarations']:
        source = sources[declaration['source']]
        require(sha(source) == declaration['source_sha256'], 'declaration source')
        line = source.decode().splitlines()[declaration['line'] - 1].strip()
        require(line == declaration['declaration'], 'physical test declaration')
    if names:
        expected_filtered = 0 if number == 2 else 1091
        require(re.search(r'test result: ok\. %d passed; 0 failed; 0 ignored; 0 measured; %d filtered out;'
                          % (len(names), expected_filtered), text), 'test summary')
    if number in [3, 4]:
        require(len(observations) == 2 and
                {x['case'] for x in observations} == {'preserve_split_sum', 'resident_split_sum'}, 'diagnostic cases')
        require(stderr.decode().count('panicked at') == 2 and
                'mm_core.rs:137:' in stderr.decode() and 'mm_core.rs:143:' in stderr.decode(), 'original panic sites')
        for observation in observations:
            require(observation['observed'] == 'panic' and observation['expected'] == 'Err(OverCommitted)'
                    and observation['source_state_unchanged'] and observation['ledger_unchanged']
                    and observation['allocated_backing_bytes'] == 0, 'current observation')
    require('--offline' in meta['argv'] and (number == 1 or '--locked' in meta['argv']), 'offline locked builds')
    if number == 2:
        require(meta['argv'][1] == 'test' and '--lib' in meta['argv'] and
                'mm_core::tests::' in meta['argv'] and '--test-threads=1' in meta['argv'], 'module selection')
    if number in [3, 4]:
        require(meta['argv'][1] == 'run' and ('--release' in meta['argv']) == (number == 4), 'diagnostic profile')
    if number == 5:
        require(meta['argv'] == ['cargo', 'test', '--locked', '--offline', '-p', 'sos-kernel',
                                '--lib', '--features', 'formal-c3,c4-memory-import',
                                'fault::tests::mm_stack_growth_plan_and_kernel_zero_install_form_one_host_closed_loop',
                                '--', '--exact', '--test-threads=1'], 'kernel exact selection')
    all_names.extend(names)
    all_observations.extend(observations)
require(len(set(all_names)) == len(all_names) == derived['unique_passed'] == summary['unit_tests_passed'] == 15, 'unique tests')
require(sorted(all_names) == derived['names'] and derived['failed'] == derived['ignored'] == 0, 'derived tests')
require(len(all_observations) == derived['diagnostic_observations'] == summary['debug_release_observation_case_count'] == 4
        and derived['observations_are_not_tests_or_repairs'], 'diagnostic separation')
require(previous_end <= utc(post['utc']), 'post-run time')

cleanup = read_json('cleanup.json')
require(cleanup['initially_absent'] and cleanup['before_kib'] == 807764 and not cleanup['final_exists'], 'owned cleanup')
require(utc(cleanup['start_utc']) <= utc(cleanup['end_utc']), 'cleanup time')
require(len(cleanup['preserved_paths_before']) == 16 and
        cleanup['preserved_paths_before'] == cleanup['preserved_paths_after'] and
        all(cleanup['preserved_paths_after'].values()), 'preserved artifacts')
concurrent = read_json('concurrent-work-preserved.json')
require(len(concurrent['tracked_paths_excluded']) == 6 and
        len(concurrent['untracked_openspec_paths_excluded']) == 42, 'parallel work scope')
delivery = read_json('delivery/owned-scope.json')
require(delivery['baseline'] == baseline['head'] and delivery['review_rows'] == 18
        and delivery['unchecked_tasks'] == 4 and delivery['checked_tasks'] == 0, 'delivery scope')
require(len(delivery['owned_non_evidence_paths']) == 7 and
        all(path.startswith('openspec/changes/') for path in delivery['owned_non_evidence_paths']), 'no implementation edits')
strict = read_json('delivery/openspec-strict.json')
require(strict['head'] == baseline['head'] and len(strict['checks']) == 2, 'strict check scope')
last_end = None
for change, check in zip(['mm-commitment-candidate-overflow', 'poc-to-target-cutover'], strict['checks']):
    require(check['argv'] == ['openspec', 'validate', change, '--strict']
            and check['cwd'] == str(R) and check['rc'] == 0, 'strict command')
    start, end = utc(check['start_utc']), utc(check['end_utc'])
    require(start <= end and (last_end is None or last_end <= start), 'strict ordering')
    last_end = end
    for stream in ['stdout', 'stderr']:
        require(sha((E / 'delivery' / check[stream + '_file']).read_bytes()) ==
                check[stream + '_sha256'], 'strict raw output')
docs = read_json('delivery/document-checks.json')
require(docs['review_rows']['ids'] == ['C%02d' % n for n in range(1, 19)]
        and docs['review_rows']['actual'] == 18, 'document rows')
require(docs['tasks']['unchecked_actual'] == 4 and docs['tasks']['checked_actual'] == 0, 'document tasks')
require(docs['markdown_relative_links']['checked'] == 10 and
        docs['markdown_relative_links']['missing'] == [] and
        all(x['exists'] for x in docs['markdown_relative_links']['entries']), 'document links')
whitespace = read_json('delivery/cached-check.json')
require(whitespace['rc'] == 2 and whitespace['filtered_check']['rc'] == 0
        and len(whitespace['exact_raw_eof_whitelist']) == 3, 'whitespace classification')
for stream in ['stdout', 'stderr']:
    raw_output = gzip.decompress((E / 'delivery' / whitespace[stream + '_file']).read_bytes())
    require(sha(raw_output) == whitespace[stream + '_sha256'], 'whitespace raw output')
for entry in whitespace['exact_raw_eof_whitelist']:
    relative = Path(entry['path']).relative_to(E.relative_to(R))
    saved = (E / relative).read_bytes()
    require(sha(saved) == entry['sha256'] and saved.endswith(b'\n\n')
            and len(saved.splitlines()) == entry['line'], 'raw EOF whitelist')
print(json.dumps({'ok': True, 'baseline': baseline['head'], 'files_verified': len(entries),
                  'git_inputs_verified': len(inputs), 'commands_verified': 5,
                  'unique_host_tests': 15, 'current_panic_observations': 4,
                  'review_rows': 18, 'implementation_changed': False,
                  'historical_evidence_only': True}, ensure_ascii=False))
