#!/usr/bin/env python3
"""Read-only verification; does not execute tests, signing or guest code."""
from pathlib import Path
import collections
import datetime
import hashlib
import json
import re
import subprocess

E = Path(__file__).resolve().parent
R = next(p for p in E.parents if (p / '.git').exists())


def read(path):
    return json.loads((E / path).read_text())


def sha(body):
    return hashlib.sha256(body).hexdigest()


def require(ok, message):
    if not ok:
        raise AssertionError(message)


def git(*args):
    return subprocess.check_output(['git', *args], cwd=R)


manifest = read('manifest.json')
paths = [x['path'] for x in manifest['files']]
require(len(paths) == len(set(paths)) == manifest['files_count'], 'manifest count')
require(sorted(paths) == sorted(p.relative_to(E).as_posix() for p in E.rglob('*')
                               if p.is_file() and p.name != 'manifest.json'), 'manifest file set')
for item in manifest['files']:
    b = (E / item['path']).read_bytes()
    require(sha(b) == item['sha256'] and len(b) == item['bytes'], item['path'])
report = (R / manifest['report']['path']).read_bytes()
require(sha(report) == manifest['report']['sha256'], 'report SHA')
require(re.findall(r'^\| (E\d+) \|', report.decode(), re.M)
        == ['E%02d' % n for n in range(1, 23)], '22 audit rows')
baseline = read('baseline-inputs.json')
B = baseline['head']
require(B == manifest['baseline'] and baseline['inputs_count'] == len(baseline['inputs']) == 25,
        '25 Git inputs')
sources = {}
for path, item in baseline['inputs'].items():
    b = git('cat-file', 'blob', item['git_blob'])
    require(git('rev-parse', B + ':' + path).decode().strip() == item['git_blob']
            and sha(b) == item['sha256'] and len(b) == item['bytes'], path)
    sources[path] = b

copies = read('original-copy-map.json')
require(len(copies) == 22 and {x['saved'] for x in copies}
        == {p.relative_to(E).as_posix() for p in (E / 'runs').iterdir()}, '22 original files')
for item in copies:
    b = (E / item['saved']).read_bytes()
    require(sha(b) == item['sha256'] and len(b) == item['bytes'], 'original log bytes')
pre, post = read('runs/pre-run.json'), read('runs/post-run.json')
require(pre['head'] == post['head'] == B and pre['input_sha256'] == post['input_sha256']
        and pre['cache_initially_absent'], 'test source/cache baseline')
for path, digest in pre['input_sha256'].items():
    require(sha(sources[path]) == digest and sha((R / path).read_bytes()) == digest, 'actual source SHA')
inventory = read('inventory.json')
require(sha((E / 'inventory.json').read_bytes()) == pre['inventory_sha256']
        and inventory['repository']['head'] == B and len(inventory['physical_inputs']) == 9
        and len(inventory['test_declarations']) == 40
        and not inventory['execution']['cargo_tests_run_by_this_agent'], 'unexecuted inventory')
for item in inventory['physical_inputs']:
    require(sha(sources[item['path']]) == item['sha256'], 'inventory source SHA')
old_inventory = read('inventory-initial.json')
require(old_inventory['physical_inputs'] == inventory['physical_inputs'], 'initial input identity')
require([(x['source'], x['fn_line']) for x in old_inventory['test_declarations']]
        == [(x['source'], x['fn_line']) for x in inventory['test_declarations']], 'metadata-only correction')

summary, actual = read('runs/summary.json'), read('actual-tests.json')
require(summary['requested_commands'] == summary['executed_commands'] == actual['commands'] == 6
        and summary['selected'] == summary['passed'] == actual['selected'] == actual['passed']
        == len(actual['tests']) == 40 and summary['failed'] == 0 and summary['stopped'] is None,
        'six commands / 40 passes')
require(actual['failed'] == actual['ignored'] == actual['zero_selected'] == 0, 'no failed/ignored/zero selected')
selectors = [('-p', 'entropy-core', '--lib'),
             ('-p', 'shared', '--lib', 'random_service::tests::'),
             ('-p', 'shared', '--lib', 'entropy_source::tests::'),
             ('-p', 'scriptos-system-services', '--bin', 'scriptos-entropy'),
             ('-p', 'scriptos-system-services', '--lib', 'tests::bootstrap_retry_'),
             ('-p', 'scriptos-system-services', '--lib', 'tests::rng_completion_')]
for n, selector in enumerate(selectors, 1):
    run = read('runs/%02d.json' % n)
    count = [24, 2, 3, 7, 3, 1][n - 1]
    require(run['rc'] == 0 and run['argv'] == ['cargo', 'test', '--locked', '--offline', *selector,
                                             '--', '--nocapture', '--test-threads=1']
            and run['env']['CARGO_TARGET_DIR'] == pre['cache'] and run['cwd'] == str(R), 'actual command')
    start, end = map(datetime.datetime.fromisoformat, [run['start_utc'], run['end_utc']])
    require(start.utcoffset().total_seconds() == end.utcoffset().total_seconds() == 0 and start <= end, 'UTC')
    out, err = [(E / 'runs' / run[k + '_file']).read_bytes() for k in ['stdout', 'stderr']]
    require(sha(out) == run['stdout_sha256'] and sha(err) == run['stderr_sha256'], 'raw command SHA')
    names = re.findall(r'^test (\S+) \.\.\. ok$', out.decode(), re.M)
    require(len(names) == count and run['selected_count'] == run['passed_count'] == count
            and run['failed_count'] == 0 and len(run['binaries']) == 1
            and run['binaries'][0]['ignored_count'] == 0
            and names == run['binaries'][0]['test_names']
            and re.findall(r'^running (\d+) tests?$', out.decode(), re.M) == [str(count)]
            and len(re.findall(r'^test result: ok\.', out.decode(), re.M)) == 1, 'actual selected names/results')
    require(run['head_after'] == B and run['source_sha256_after'] == pre['input_sha256'], 'per-command inputs')
    tests = [x for x in actual['tests'] if x['command'] == n]
    require([x['name'] for x in tests] == names, 'actual declaration order')
    for item in tests:
        line = sources[item['source']].decode().splitlines()[item['line'] - 1].strip()
        require(sha(sources[item['source']]) == item['source_sha256'] and line == item['declaration']
                and line.startswith('fn ' + item['name'].split('::')[-1] + '('), 'physical fn declaration')
        declarations = [x for x in inventory['test_declarations']
                        if x['source'] == item['source'] and x['module_qualified_name'] == item['name']]
        require(len(declarations) == 1 and declarations[0]['category'] == item['category'], 'execution category')
require(collections.Counter(x['category'] for x in actual['tests']) == {
    'mechanism_state_machine': 1, 'deterministic_mechanism': 1, 'production_state_machine': 19,
    'crypto_known_answer': 3, 'pure_codec': 5, 'runtime_helper': 6,
    'static_source_assertion': 1, 'pure_transport_helper': 4}, 'test layers')
facts = read('finding-facts.json')
require(facts['baseline'] == B and len(facts['excerpts']) == 9, 'nine finding excerpts')
for item in facts['excerpts']:
    b = sources[item['path']]
    text = '\n'.join(b.decode().splitlines()[item['first_line'] - 1:item['last_line']]) + '\n'
    require(sha(b) == item['source_sha256'] and text == item['text']
            and sha(text.encode()) == item['text_sha256'], 'source/spec excerpt')
for item in read('task-scope-snapshots.json')['snapshots']:
    require(sha(item['text'].encode()) == item['text_sha256']
            and len(item['text'].splitlines()) == item['last_line'] - item['first_line'] + 1, 'working snapshot')
shared = read('shared-index-scope.json')
require(shared['baseline'] == B and len(shared['files']) == 2, 'shared index scope')
for item in shared['files']:
    body = sources[item['path']]
    require(sha(body) == item['baseline_sha256'], 'shared baseline')
    text = body.decode()
    for edit in item['edits']:
        if edit['kind'] == 'append':
            text += edit['addition']
        else:
            require(edit['kind'] == 'after' and text.count(edit['marker']) == 1, 'index anchor')
            text = text.replace(edit['marker'], edit['marker'] + edit['addition'])
        require((R / item['path']).read_text().count(edit['addition']) == 1, 'working addition retained')
    require(sha(text.encode()) == item['candidate_sha256'], 'HEAD-only shared candidate')
changes = ['poc-to-target-cutover', 'entropy-random-quality-rejection-contract',
           'random-secret-reclaim-evidence-reconciliation']
for n, change in enumerate(changes, 1):
    v = read('validation/%02d.json' % n)
    require(v['argv'] == ['openspec', 'validate', change, '--strict'] and v['rc'] == 0, 'strict validation')
    for kind in ['stdout', 'stderr']:
        require(sha((E / 'validation' / v[kind + '_file']).read_bytes()) == v[kind + '_sha256'], 'validation SHA')
for change in changes[1:]:
    for item in manifest['proposals'][change]:
        require(sha((R / item['path']).read_bytes()) == item['sha256'], 'proposal SHA')
    require('[x]' not in (R / 'openspec/changes' / change / 'tasks.md').read_text(), 'implementation still proposed')
cleanup = read('cleanup.json')
require(cleanup['cache'] == pre['cache'] and cleanup['du_kib'] == 451272
        and cleanup['removed'] and cleanup['raw_logs_retained'] and not Path(cleanup['cache']).exists(), 'owned cache removed')
require(not git('diff', '--name-only', B, '--', 'crates', 'Cargo.toml', 'Cargo.lock').strip(), 'production unchanged')
print('Verified: 22 clauses; 40 actual host passes with one source assertion; 25 Git inputs; two PROPOSED changes; three strict validations; no production change; owned cache removed.')
