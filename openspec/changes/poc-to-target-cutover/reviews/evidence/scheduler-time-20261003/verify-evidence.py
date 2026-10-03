#!/usr/bin/env python3
"""Read-only audit verification. Does not run Cargo or change the checkout."""
from pathlib import Path
import datetime
import gzip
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
for path, item in manifest['artifacts'].items():
    b = (R / path).read_bytes()
    require(sha(b) == item['sha256'] and len(b) == item['bytes'], path)

baseline = read('baseline-inputs.json')
B = baseline['head']
require(B == manifest['baseline'] and len(baseline['inputs']) == 20, '20 Git inputs')
sources = {}
for path, item in baseline['inputs'].items():
    b = git('cat-file', 'blob', item['git_blob'])
    require(git('rev-parse', B + ':' + path).decode().strip() == item['git_blob']
            and sha(b) == item['sha256'] and len(b) == item['bytes'], path)
    sources[path] = b

copies = read('original-copy-map.json')
require(len(copies) == 88 and {x['saved'] for x in copies}
        == {p.relative_to(E).as_posix() for p in (E / 'runs').iterdir()}, '88 original files')
for item in copies:
    b = (E / item['saved']).read_bytes()
    require(sha(b) == item['saved_sha256'], 'saved log SHA')
    if item['compression'] == 'gzip':
        b = gzip.decompress(b)
    else:
        require(item['compression'] is None, 'compression format')
    require(sha(b) == item['original_sha256'] and len(b) == item['original_bytes'], 'original bytes')

pre, post = read('runs/pre-run.json'), read('runs/post-run.json')
require(pre['head'] == post['head'] == B and pre['source_sha256'] == post['source_sha256']
        and pre['cache_initially_absent'], 'test baseline/owned cache')
for path, digest in pre['source_sha256'].items():
    require(sha(sources[path]) == digest and sha((R / path).read_bytes()) == digest, 'test source SHA')

summary, actual, selection = read('runs/summary.json'), read('actual-tests.json'), read('selection.json')
require(summary['requested_commands'] == summary['executed_commands'] == actual['commands']
        == actual['selected'] == actual['passed'] == len(actual['tests']) == 28, '28 actual passes')
require(summary['failed'] == actual['failed'] == actual['ignored'] == actual['zero_selected'] == 0
        and summary['stopped'] is None, 'no failure or zero selection')
require(selection['baseline_head'] == B and len(selection['tests']) == pre['selection_count'] == 28
        and pre['selection'] == selection['tests'], '28 selections')
classes = {'host_fixture': 0, 'pure_helper': 0, 'source_assertion': 0}
source_numbers, helper_numbers = {8, 9, 10, 11, 17}, {5, 16}
for number, (item, selected) in enumerate(zip(actual['tests'], selection['tests']), 1):
    run = read('runs/%02d.json' % number)
    name = item['name']
    require(run['number'] == item['number'] == number and run['name'] == name == selected['name']
            and run['rc'] == 0, 'exact command name/RC')
    require(run['argv'] == ['cargo', 'test', '--locked', '--offline', '-p', 'sos-kernel',
                           '--features', 'formal-c3,c4-memory-import', '--lib', name,
                           '--', '--exact', '--nocapture', '--test-threads=1'], 'exact Cargo argv')
    require(run['env']['CARGO_TARGET_DIR'] == pre['cache']
            and run['env']['RUST_MIN_STACK'] == '67108864', 'host environment')
    start, end = map(datetime.datetime.fromisoformat, [run['start_utc'], run['end_utc']])
    require(start.utcoffset().total_seconds() == end.utcoffset().total_seconds() == 0
            and start <= end, 'UTC order')
    out = (E / 'runs' / run['stdout_file']).read_bytes()
    err = gzip.decompress((E / 'runs' / (run['stderr_file'] + '.gz')).read_bytes())
    require(sha(out) == run['stdout_sha256'] and sha(err) == run['stderr_sha256'], 'command raw SHA')
    text = out.decode()
    names = re.findall(r'^test (\S+) \.\.\. ok$', text, re.M)
    results = re.findall(r'^test result: (.+)$', text, re.M)
    require(names == [name] and re.findall(r'^running (\d+) tests?$', text, re.M) == ['1']
            and len(results) == 1 and results[0].startswith('ok. 1 passed; 0 failed; 0 ignored;')
            and 'test result: ' + results[0] == item['result'], 'one actual test result')
    source = item['source']
    require(source == selected['file'] == run['declaration_file']
            and sha(sources[source]) == item['source_sha256'], 'test source identity')
    lines = sources[source].decode().splitlines()
    require(item['declaration_line'] == selected['line'] == run['declaration_line']
            and lines[item['declaration_line'] - 1].strip() == item['declaration']
            and item['declaration'].startswith('fn ' + name.split('::')[-1] + '('), 'physical declaration')
    cls = 'source_assertion' if number in source_numbers else 'pure_helper' if number in helper_numbers else 'host_fixture'
    require(item['classification'] == cls, 'independent classification')
    classes[cls] += 1
require(classes == actual['classification'] == {'host_fixture': 21, 'pure_helper': 2, 'source_assertion': 5}, '21/2/5')

choice = read('existing-policy-choice.json')
line = sources[choice['path']].decode().splitlines(keepends=True)[choice['first_line'] - 1]
require(choice['head'] == B and line == choice['text']
        and sha(line.encode()) == choice['text_sha256'] and '2026-09-30 选定就绪抢占' in line,
        'existing user policy choice')
scope = read('task-scope-snapshots.json')
require(len(scope['snapshots']) == 4, 'four task snapshots')
for item in scope['snapshots']:
    require(sha(item['text'].encode()) == item['text_sha256'], 'saved task scope SHA')
    require(len(item['text'].splitlines()) == item['last_line'] - item['first_line'] + 1, 'task excerpt lines')

shared = read('shared-index-scope.json')
require(shared['baseline'] == B and len(shared['files']) == 2, 'two shared index additions')
for item in shared['files']:
    body = git('cat-file', 'blob', item['baseline_blob'])
    require(git('rev-parse', B + ':' + item['path']).decode().strip() == item['baseline_blob']
            and sha(body) == item['baseline_sha256'], 'shared baseline SHA')
    text = body.decode()
    for edit in item['edits']:
        if edit['kind'] == 'append':
            text += edit['addition']
        else:
            require(edit['kind'] == 'after' and text.count(edit['marker']) == 1, 'shared insertion anchor')
            text = text.replace(edit['marker'], edit['marker'] + edit['addition'])
        require((R / item['path']).read_text().count(edit['addition']) == 1, 'working insertion retained')
    require(sha(text.encode()) == item['candidate_sha256'], 'HEAD-only index candidate')

validations = read('validation/commands.json')
require([x['change'] for x in validations] == ['poc-to-target-cutover',
        'scheduler-readiness-preemption-contract', 'kernel-stack-fact-reconciliation'], 'three strict validations')
for item in validations:
    require(item['rc'] == 0 and item['argv'] == ['openspec', 'validate', item['change'], '--strict'], 'strict RC')
    for kind in ['stdout', 'stderr']:
        b = (E / 'validation' / item[kind + '_file']).read_bytes()
        require(sha(b) == item[kind + '_sha256'], 'validation raw SHA')

newtasks = (R / 'openspec/changes/scheduler-readiness-preemption-contract/tasks.md').read_text()
require(len(re.findall(r'^- \[ \]', newtasks, re.M)) == 4 and '- [x]' not in newtasks, 'new proposal unimplemented')
oldtasks = (R / 'openspec/changes/kernel-stack-fact-reconciliation/tasks.md').read_text()
require(re.search(r'^- \[ \] 2\.1 ', oldtasks, re.M)
        and re.search(r'^- \[ \] 2\.2 ', oldtasks, re.M), 'stack sync still unimplemented')
cleanup = read('cleanup.json')
require(cleanup['cache'] == pre['cache'] and cleanup['du_kib'] == 772160
        and cleanup['removed'] and cleanup['raw_logs_retained']
        and not Path(cleanup['cache']).exists(), 'owned Cargo cache removed')
report = (R / manifest['report']).read_text()
require(re.findall(r'^\| (S\d+) \|', report, re.M) == ['S%02d' % n for n in range(1, 19)], '18 audit rows')
require(not git('diff', '--name-only', B, '--', 'crates', 'Cargo.toml', 'Cargo.lock').strip(), 'production unchanged')
print('Verified: 18 audit rows; 28 actual passes (21 host / 2 helper / 5 source); 20 Git inputs; 88 original logs; three strict validations; proposals unimplemented; owned cache removed.')
