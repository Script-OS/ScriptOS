#!/usr/bin/env python3
"""Verify this bounded historical audit without running Cargo or changing files."""
from pathlib import Path
import datetime, gzip, hashlib, json, re, subprocess

E = Path(__file__).resolve().parent
R = next(p for p in E.parents if (p / '.git').exists())
def read(p): return json.loads((E / p).read_text())
def sha(b): return hashlib.sha256(b).hexdigest()
def require(ok, message):
    if not ok: raise AssertionError(message)
def git(*args): return subprocess.check_output(['git', *args], cwd=R)

manifest = read('manifest.json')
entries = manifest['files']
paths = [x['path'] for x in entries]
require(len(paths) == len(set(paths)) == manifest['files_count'], 'manifest count')
require(sorted(paths) == sorted(p.relative_to(E).as_posix() for p in E.rglob('*')
                               if p.is_file() and p.name != 'manifest.json'), 'exact file set')
for x in entries:
    b = (E / x['path']).read_bytes()
    require(sha(b) == x['sha256'] and len(b) == x['bytes'], x['path'])
baseline = read('baseline-inputs.json')
B = baseline['head']
require(B == manifest['baseline'], 'baseline')
sources = {}
for p, x in baseline['inputs'].items():
    b = git('cat-file', 'blob', x['git_blob'])
    require(git('rev-parse', B + ':' + p).decode().strip() == x['git_blob']
            and sha(b) == x['sha256'] and len(b) == x['bytes'], p)
    sources[p] = b
copies = read('original-copy-map.json')
require({x['saved'] for x in copies} == {p.relative_to(E).as_posix()
                                       for p in (E / 'runs').iterdir()}, 'raw scope')
raw = {}
for x in copies:
    saved = (E / x['saved']).read_bytes()
    b = gzip.decompress(saved) if x['compression'] == 'gzip' else saved
    require(sha(saved) == x['saved_sha256'] and sha(b) == x['original_sha256']
            and len(b) == x['bytes'], 'raw byte preservation')
    raw[x['original']] = b
def meta(p): return json.loads(raw[p])
life = 'crates/sos-kernel/src/lifecycle.rs'
def reconstruct(patch, path):
    lines = sources[path].decode().splitlines(keepends=True)
    out, offset = [], 0
    for line in patch.decode().splitlines(keepends=True):
        if line.startswith('diff --git '):
            require(line.strip() == 'diff --git a/' + path + ' b/' + path, 'patch file')
        elif line.startswith(('index ', '--- ', '+++ ')): continue
        elif line.startswith('@@ '):
            start = int(re.match(r'@@ -(\d+)', line)[1]) - 1
            out.extend(lines[offset:start]); offset = start
        elif line.startswith(' '):
            require(lines[offset] == line[1:], 'patch context')
            out.append(line[1:]); offset += 1
        elif line.startswith('+'): out.append(line[1:])
        else: raise AssertionError('expected additive test-only patch')
    out.extend(lines[offset:])
    return ''.join(out).encode()
v1 = reconstruct(raw['observation-10.patch'], life)
v2 = reconstruct(raw['observation-11.patch'], life)
require(sha(v1) == meta('10-pre.json')['source_sha256'][life], 'first observation source')
require(sha(v2) == meta('11-pre.json')['source_sha256'][life]
        and v2 == gzip.decompress((E / 'final-observation-lifecycle.rs.gz').read_bytes()), 'corrected source')
for file, patch in [('crates/sos-kernel/src/boot_generation.rs', 'inherited-boot-generation.patch'),
                    ('crates/system-services/src/mm_registry.rs', 'inherited-mm-registry.patch')]:
    require(sha(reconstruct((E / patch).read_bytes(), file))
            == meta('11-post.json')['source_sha256'][file], 'inherited test source')
require(meta('pre-run.json')['head'] == B and meta('post-run.json')['head'] == B
        and meta('pre-run.json')['cache_initially_absent'], 'root source/cache baseline')
require(meta('10-pre.json')['cache_initially_absent'], 'observation cache ownership')
require(meta('10-pre.json')['source_sha256'] == meta('10-post.json')['source_sha256']
        and meta('11-pre.json')['source_sha256'] == meta('11-post.json')['source_sha256'], 'stable runs')
actual = read('actual-tests.json')
require(actual['command_count'] == len(actual['commands']) == 11
        and actual['existing_passed'] == 9 and actual['observations'] == 1, 'actual counts')
names = []
for n, item in enumerate(actual['commands'], 1):
    m = meta('%02d.json' % n)
    out, err = raw[m['stdout_file']], raw[m['stderr_file']]
    require(m['number'] == n and m['rc'] == item['rc'] == (101 if n == 10 else 0), 'actual RC')
    require(sha(out) == m['stdout_sha256'] and sha(err) == m['stderr_sha256'], 'actual output')
    require(m['argv'][:5] == ['cargo', 'test', '-p', 'sos-kernel', '--lib']
            and m['argv'][-3:] == ['--', '--exact', '--nocapture'], 'actual command')
    require(m['env']['CARGO_TARGET_DIR'] == meta('pre-run.json')['cache_path'] if n <= 9
            else m['env']['CARGO_TARGET_DIR'] == meta('10-pre.json')['cache'], 'owned target')
    start = datetime.datetime.fromisoformat(m['start_utc'])
    end = datetime.datetime.fromisoformat(m['end_utc'])
    require(start.utcoffset().total_seconds() == end.utcoffset().total_seconds() == 0
            and start <= end, 'UTC order')
    text = out.decode()
    found = re.findall(r'^test (\S+) \.\.\.', text, re.M)
    require(found == item['names'] and len(found) == item['selected'] == (0 if n == 10 else 1), 'exact selection')
    require(re.findall(r'^test result: .*$', text, re.M) == item['result_lines'], 'raw summary')
    if n == 10:
        require(not out and b'CompletionClosureKind' in err and b'mutability' in err, 'original compile failure')
    else:
        require('test result: ok. 1 passed; 0 failed;' in text, 'one selected test passed')
        require(m['argv'][5] == found[0], 'exact filter')
    src = v2 if n == 11 else sources[life]
    for d in item['declarations']:
        require(sha(src) == d['source_sha256'] and src.decode().splitlines()[d['line'] - 1].strip()
                == d['declaration'], 'physical declaration')
    if n <= 9: names.extend(found)
require(len(names) == len(set(names)) == 9, 'nine unique existing tests')
require(b'typed PublishedD90 completion, scrubbed=6; Close before/after ACK=StalePermit'
        in raw['11.stdout'], 'current behavior marker')
require(read('cleanup.json')['all_owned_targets_removed'], 'cache cleanup')
report = R / 'openspec/changes/poc-to-target-cutover/reviews/20261003-d90-completion.md'
require(re.findall(r'^\| (D\d{2}) \|', report.read_text(), re.M)
        == ['D%02d' % n for n in range(1, 15)], 'fourteen rows')
tasks = R / 'openspec/changes/start-permit-terminal-observation-lifetime/tasks.md'
require(tasks.read_text().count('- [ ] ') == 4 and '- [x]' not in tasks.read_text(), 'unimplemented tasks')
print('PASS: manifest, Git inputs, 11 actual commands, 9 existing tests, 1 current-behavior observation, 14 rows, 4 unimplemented tasks')
