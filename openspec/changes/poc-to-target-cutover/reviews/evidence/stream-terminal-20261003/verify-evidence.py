#!/usr/bin/env python3
"""Read-only verification of saved contracts and the explicit runtime gap."""
from pathlib import Path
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
require(sha(report) == manifest['report']['sha256'] and len(report) == manifest['report']['bytes'], 'report SHA')
require(re.findall(r'^\| (I\d+) \|', report.decode(), re.M) == ['I%02d' % n for n in range(1, 21)], '20 audit rows')

baseline = read('baseline-inputs.json')
B = baseline['head']
require(B == manifest['baseline'] and baseline['inputs_count'] == len(baseline['inputs']) == 35, '35 Git inputs')
sources = {}
for path, item in baseline['inputs'].items():
    b = git('cat-file', 'blob', item['git_blob'])
    require(git('rev-parse', B + ':' + path).decode().strip() == item['git_blob']
            and sha(b) == item['sha256'] and len(b) == item['bytes'], path)
    sources[path] = b

copies = read('original-copy-map.json')
require(len(copies) == 9 and {x['saved'] for x in copies}
        == {p.relative_to(E).as_posix() for p in (E / 'runs').iterdir()}, 'nine original files')
for item in copies:
    b = (E / item['saved']).read_bytes()
    require(sha(b) == item['sha256'] and len(b) == item['bytes'], 'original log bytes')
pre, post = read('runs/pre-run.json'), read('runs/post-run.json')
require(pre['head'] == post['head'] == B and pre['source_sha256'] == post['source_sha256']
        and pre['cache_initially_absent'], 'test source/cache baseline')
for path, digest in pre['source_sha256'].items():
    require(sha(sources[path]) == digest and sha((R / path).read_bytes()) == digest, 'actual source SHA')

summary, actual = read('runs/summary.json'), read('actual-tests.json')
require(summary['requested_commands'] == summary['executed_commands'] == actual['commands'] == 2
        and summary['selected'] == summary['passed'] == actual['selected'] == actual['passed']
        == len(actual['tests']) == 16 and summary['all_rc_zero'], 'two commands / 16 actual passes')
require(actual['failed'] == actual['ignored'] == actual['zero_selected'] == 0, 'no failure/ignored/zero selection')
for number, target in enumerate(['entry_contract', 'assembly_data_grant'], 1):
    run = read('runs/%02d.json' % number)
    require(run['number'] == number and run['target'] == target and run['rc'] == 0
            and run['argv'] == ['cargo', 'test', '--locked', '--offline', '-p', 'shared',
                               '--test', target, '--', '--nocapture', '--test-threads=1']
            and run['env']['CARGO_TARGET_DIR'] == pre['cache'], 'actual command')
    start, end = map(datetime.datetime.fromisoformat, [run['start_utc'], run['end_utc']])
    require(start.utcoffset().total_seconds() == end.utcoffset().total_seconds() == 0 and start <= end, 'UTC order')
    out, err = [(E / 'runs' / run[kind + '_file']).read_bytes() for kind in ['stdout', 'stderr']]
    require(sha(out) == run['stdout_sha256'] and sha(err) == run['stderr_sha256'], 'command log SHA')
    names = re.findall(r'^test (\S+) \.\.\. ok$', out.decode(), re.M)
    result = re.findall(r'^test result: .+$', out.decode(), re.M)
    require(names == run['actual_names'] and len(names) == 8
            and re.findall(r'^running (\d+) tests?$', out.decode(), re.M) == run['running_counts'] == ['8']
            and result == run['result_lines'] and len(result) == 1
            and result[0].startswith('test result: ok. 8 passed; 0 failed; 0 ignored;'), 'eight actual names/results')
    declarations = [x for x in actual['tests'] if x['command'] == number]
    require([x['name'] for x in declarations] == names, 'actual declaration order')
    source = 'crates/shared/tests/' + target + '.rs'
    lines = sources[source].decode().splitlines()
    for item in declarations:
        require(item['source'] == source and item['binary'] == target
                and sha(sources[source]) == item['source_sha256']
                and lines[item['line'] - 1].strip() == item['declaration']
                and item['declaration'].startswith('fn ' + item['name'] + '(')
                and item['classification'] == 'host_codec_fixture', 'physical codec declaration')

reuse = read('reused-packaging-evidence.json')
require(reuse['this_audit_baseline'] == B and reuse['not_rerun']
        and reuse['reused_passes'] == sum(len(x['declarations']) for x in reuse['runs']) == 8, 'eight reused / not rerun')
for path, item in reuse['evidence_files'].items():
    b = (R / path).read_bytes()
    require(sha(b) == item['sha256'] and len(b) == item['bytes'], 'old evidence SHA')
require(not git('diff', '--name-only', reuse['baseline'], B, '--', 'crates', 'Cargo.toml', 'Cargo.lock').strip(),
        'reused source and fixtures unchanged')
old_root = R / 'openspec/changes/poc-to-target-cutover/reviews/evidence/dependency-native-load-20261003'
old_manifest = json.loads((old_root / 'manifest.json').read_text())
require(old_manifest['baseline'] == reuse['baseline'], 'old execution baseline')
for run in reuse['runs']:
    old_run = json.loads((old_root / 'runs' / ('%02d.json' % int(run['command']))).read_text())
    out = (old_root / 'runs' / old_run['stdout_file']).read_bytes()
    require(old_run['rc'] == 0 and sha(out) == old_run['stdout_sha256'], 'old actual command RC/bytes')
    names = re.findall(r'^test (\S+) \.\.\. ok$', out.decode(), re.M)
    source = run['source']
    require(sha(sources[source]) == run['source_sha256'], 'reused test source SHA')
    lines = sources[source].decode().splitlines()
    for item in run['declarations']:
        require(names.count(item['name']) == 1 and 'initial_capability_' in item['name']
                and lines[item['line'] - 1].strip() == item['declaration'], 'reused actual name/physical declaration')

inventory = read('inventory.json')
require(inventory['metadata']['head'] == B and not inventory['metadata']['tests_executed_by_inventory_agent']
        and not inventory['metadata']['cargo_executed'], 'inventory unexecuted')
for path, digest in inventory['file_sha256'].items():
    require(sha(sources[path]) == digest, 'inventory source SHA')
require(len(inventory['tests']) == 4, 'four unexecuted inventory declarations')
for item in inventory['tests']:
    line = sources[item['source_file']].decode().splitlines()[item['declaration_line'] - 1].strip()
    require(line.startswith('fn ' + item['qualified_test_name'].split('::')[-1] + '('),
            'inventory physical fn declaration')
scope = read('task-scope-snapshots.json')
require(len(scope['snapshots']) == 5, 'five scope snapshots')
for item in scope['snapshots']:
    require(sha(item['text'].encode()) == item['text_sha256']
            and len(item['text'].splitlines()) == item['last_line'] - item['first_line'] + 1, 'saved task/design excerpt')
shared = read('shared-index-scope.json')
require(shared['baseline'] == B and len(shared['files']) == 2, 'two shared index additions')
for item in shared['files']:
    body = git('cat-file', 'blob', item['baseline_blob'])
    require(git('rev-parse', B + ':' + item['path']).decode().strip() == item['baseline_blob']
            and sha(body) == item['baseline_sha256'], 'shared baseline')
    text = body.decode()
    for edit in item['edits']:
        if edit['kind'] == 'append':
            text += edit['addition']
        else:
            require(edit['kind'] == 'after' and text.count(edit['marker']) == 1, 'index anchor')
            text = text.replace(edit['marker'], edit['marker'] + edit['addition'])
        require((R / item['path']).read_text().count(edit['addition']) == 1, 'working addition retained')
    require(sha(text.encode()) == item['candidate_sha256'], 'HEAD-only shared candidate')
validation = read('validation/command.json')
require(validation['argv'] == ['openspec', 'validate', 'poc-to-target-cutover', '--strict']
        and validation['rc'] == 0, 'strict OpenSpec validation')
for kind in ['stdout', 'stderr']:
    b = (E / 'validation' / validation[kind + '_file']).read_bytes()
    require(sha(b) == validation[kind + '_sha256'], 'validation raw SHA')
cleanup = read('cleanup.json')
require(cleanup['cache'] == pre['cache'] and cleanup['du_kib'] == 76856 and cleanup['removed']
        and cleanup['raw_logs_retained'] and not Path(cleanup['cache']).exists(), 'owned cache removed')
require(not git('diff', '--name-only', B, '--', 'crates', 'Cargo.toml', 'Cargo.lock').strip(), 'production unchanged')
print('Verified: 20 clauses; 16 newly executed codec passes; eight separately reused packaging passes; 35 Git inputs; strict OpenSpec; no runtime change; owned cache removed.')
