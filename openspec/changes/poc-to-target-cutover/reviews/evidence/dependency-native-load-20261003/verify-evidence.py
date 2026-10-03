#!/usr/bin/env python3
"""Read-only verification of the saved bounded audit; never invokes Cargo."""
from pathlib import Path
import datetime
import hashlib
import json
import re
import struct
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
                               if p.is_file() and p.name != 'manifest.json'), 'file set')
for item in manifest['files']:
    b = (E / item['path']).read_bytes()
    require(sha(b) == item['sha256'] and len(b) == item['bytes'], item['path'])

baseline = read('baseline-inputs.json')
B = baseline['head']
require(B == manifest['baseline'], 'baseline')
sources = {}


def checked_blob(path, item):
    b = git('cat-file', 'blob', item['git_blob'])
    require(git('rev-parse', B + ':' + path).decode().strip() == item['git_blob']
            and sha(b) == item['sha256'] and len(b) == item['bytes'], path)
    return b


require(len(baseline['inputs']) == 35, '35 Git inputs')
for path, item in baseline['inputs'].items():
    sources[path] = checked_blob(path, item)
fixtures = read('fixtures.json')
require(fixtures['baseline_head'] == B
        and fixtures['fixture_count'] == len(fixtures['fixtures']) == 69, '69 fixtures')
fixture_bytes = {}
for item in fixtures['fixtures']:
    b = checked_blob(item['path'], item)
    fixture_bytes[item['path']] = b
    if 'manifest_header' in item:
        require(b[:8] == b'SOSPKG02' and b[16:48].hex()
                == item['manifest_header']['package_id_hex']
                and list(struct.unpack_from('<III', b, 48))
                == item['manifest_header']['version'], 'fixture manifest identity')
for name, item in fixtures['manifest_identity_version'].items():
    if not isinstance(item, dict) or 'files' not in item:
        continue
    for path in item['files']:
        b = fixture_bytes[path]
        require(b[16:48].hex() == item['package_id_hex']
                and '.'.join(map(str, struct.unpack_from('<III', b, 48)))
                == item['version'], name)

copies = read('original-copy-map.json')
require({x['saved'] for x in copies} == {p.relative_to(E).as_posix()
                                       for p in (E / 'runs').iterdir()}, 'raw file scope')
for item in copies:
    b = (E / item['saved']).read_bytes()
    require(sha(b) == item['sha256'] and len(b) == item['bytes'], 'original raw bytes')
pre, post = read('runs/pre-run.json'), read('runs/post-run.json')
require(pre['head'] == post['head'] == B
        and pre['source_sha256'] == post['source_sha256']
        and pre['cache_initially_absent'], 'test source/cache baseline')
for path, digest in pre['source_sha256'].items():
    require(sha(sources[path]) == digest, 'actual test source')

summary, actual = read('runs/summary.json'), read('actual-tests.json')
require(summary['commands'] == actual['commands'] == len(summary['runs']) == 2
        and actual['binaries'] == len(actual['runs']) == 5
        and actual['selected'] == actual['passed'] == 102
        and actual['failed'] == actual['ignored'] == actual['filtered'] == 0, 'actual counts')
qualified, binary_counts, at = [], [], 0
for number, run in enumerate(summary['runs'], 1):
    require(run == read('runs/%02d.json' % number)
            and run['number'] == '%02d' % number and run['rc'] == 0, 'actual command RC')
    require(run['argv'][:5] == ['cargo', 'test', '--locked', '--offline', '-p']
            and run['argv'][5] == ('packaging' if number == 1 else 'shared')
            and run['env']['CARGO_TARGET_DIR'] == pre['cache'], 'actual command scope')
    start, end = map(datetime.datetime.fromisoformat, [run['start_utc'], run['end_utc']])
    require(start.utcoffset().total_seconds() == end.utcoffset().total_seconds() == 0
            and start <= end, 'UTC order')
    out = (E / 'runs' / run['stdout_file']).read_bytes()
    err = (E / 'runs' / run['stderr_file']).read_bytes()
    require(sha(out) == run['stdout_sha256'] and sha(err) == run['stderr_sha256'], 'log SHA')
    binaries = re.findall(r'^\s+Running (tests/\S+\.rs) \(', err.decode(), re.M)
    blocks = re.findall(r'^running (\d+) tests?\n(.*?)^(test result: .*?)$',
                        out.decode(), re.M | re.S)
    require(len(binaries) == len(blocks) == len(run['binaries']), 'Cargo binary order')
    for binary, (count, body, result), meta in zip(binaries, blocks, run['binaries']):
        names = re.findall(r'^test (\S+) \.\.\. ok$', body, re.M)
        item = actual['runs'][at]
        at += 1
        source = 'crates/' + run['argv'][5] + '/' + binary
        require(binary == meta['binary'] == item['binary'] and source == item['source']
                and names == meta['test_names'] == [d['name'] for d in item['declarations']]
                and len(names) == int(count) == meta['selected_count'] == meta['passed_count']
                == item['selected'] == item['passed']
                and result == meta['result'] == item['result']
                and meta['failed_count'] == meta['ignored_count'] == meta['filtered_count'] == 0,
                'actual binary tests')
        require(sha(sources[source]) == item['source_sha256'], 'declaration source')
        lines = sources[source].decode().splitlines()
        for declaration in item['declarations']:
            require(lines[declaration['line'] - 1].strip() == declaration['declaration']
                    and declaration['declaration'].startswith('fn '
                        + declaration['name'].split('::')[-1] + '('), 'physical declaration')
        qualified.extend((source, name) for name in names)
        binary_counts.append(int(count))
require(binary_counts == [15, 75, 7, 1, 4]
        and len(qualified) == len(set(qualified)) == 102, '102 unique qualified tests')
correction = read('runs/metadata-correction.json')
require(sha((E / 'runs/summary.json.initial.json').read_bytes())
        == correction['summary_previous_sha256']
        and sha((E / 'runs/summary.json').read_bytes())
        == correction['summary_corrected_sha256'], 'metadata correction preserved')
for item in correction['corrections']:
    require(sha((E / 'runs' / (item['file'] + '.initial.json')).read_bytes())
            == item['previous_sha256']
            and sha((E / 'runs' / item['file']).read_bytes()) == item['corrected_sha256'],
            'initial/corrected command metadata')
consumer = read('consumer-scope.json')
require(consumer['rc'] == 0 and sha((E / 'consumer-scope.stdout').read_bytes())
        == consumer['stdout_sha256'] and sha((E / 'consumer-scope.stderr').read_bytes())
        == consumer['stderr_sha256'], 'limited caller query')
require(read('cleanup.json')['removed'] and read('cleanup.json')['du_before_kib'] == 567416,
        'owned cache cleanup record')
validation = read('openspec-validation.json')
require(validation['rc'] == 0 and validation['argv']
        == ['openspec', 'validate', 'poc-to-target-cutover', '--strict'], 'OpenSpec strict')
for stream in ['stdout', 'stderr']:
    require(sha((E / ('openspec-validation.' + stream)).read_bytes())
            == validation[stream + '_sha256'], 'validation log SHA')
for item in read('shared-index-scope.json'):
    b = git('show', B + ':' + item['path'])
    expected = b.decode().replace(item['anchor'], item['addition'] + item['anchor'], 1).encode()
    require(sha(b) == item['baseline_sha256']
            and sha(expected) == item['staged_sha256']
            and git('cat-file', 'blob', item['staged_blob']) == expected
            and item['parallel_work_preserved'], 'audit-only shared index addition')
report = R / 'openspec/changes/poc-to-target-cutover/reviews/20261003-dependency-native-load.md'
require(re.findall(r'^\| (N\d{2}) \|', report.read_text(), re.M)
        == ['N%02d' % n for n in range(1, 19)]
        and sha(report.read_bytes()) == manifest['report_sha256'], '18 bound audit rows')
print('PASS: manifest, 35 Git inputs, 69 fixtures, 2 actual commands, 5 binaries/102 tests, 18 rows, strict validation and owned cache cleanup')
