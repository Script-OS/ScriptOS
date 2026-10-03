#!/usr/bin/env python3
"""Read-only verification of historical, scoped host audit evidence."""
from pathlib import Path
import datetime, gzip, hashlib, json, re, subprocess

E = Path(__file__).resolve().parent
R = next(p for p in E.parents if (p / '.git').exists())
def read(path): return json.loads((E / path).read_text())
def sha(data): return hashlib.sha256(data).hexdigest()
def require(ok, message):
    if not ok: raise AssertionError(message)
def git(*args): return subprocess.check_output(['git', *args], cwd=R)
def utc(value):
    result = datetime.datetime.fromisoformat(value.replace('Z', '+00:00'))
    require(result.utcoffset().total_seconds() == 0, 'UTC timestamp')
    return result

manifest = read('manifest.json')
entries = manifest['files']
paths = [x['path'] for x in entries]
actual = sorted(p.relative_to(E).as_posix() for p in E.rglob('*') if p.is_file() and p.name != 'manifest.json')
require(len(paths) == len(set(paths)) == manifest['files_count'] and sorted(paths) == actual, 'exact evidence file set')
for item in entries:
    data = (E / item['path']).read_bytes()
    require(len(data) == item['bytes'] and sha(data) == item['sha256'], item['path'])

baseline = read('baseline-inputs.json')
B = baseline['head']
require(B == manifest['baseline'] and len(baseline['inputs']) == 24, 'selected baseline scope')
sources = {}
for path, fact in baseline['inputs'].items():
    data = git('cat-file', 'blob', fact['git_blob'])
    require(git('rev-parse', B + ':' + path).decode().strip() == fact['git_blob'], path + ' Git identity')
    require(len(data) == fact['bytes'] and sha(data) == fact['sha256'], path + ' baseline')
    sources[path] = data
for item in read('source-slices.json'):
    data = sources[item['source']]
    expected = b''.join(data.splitlines(keepends=True)[item['start'] - 1:item['end']])
    require(sha(data) == item['source_sha256'] and (E / item['file']).read_bytes() == expected
            and sha(expected) == item['sha256'], item['file'])

copies = read('original-copy-map.json')
require(len(copies) == 67 and {x['saved'] for x in copies} ==
        {p.relative_to(E).as_posix() for p in (E / 'runs').iterdir()}, 'raw copy scope')
originals = {}
for item in copies:
    saved = (E / item['saved']).read_bytes()
    data = gzip.decompress(saved) if item['compression'] == 'gzip' else saved
    require(sha(saved) == item['saved_sha256'] and len(data) == item['bytes'] and
            sha(data) == item['original_sha256'], item['original'])
    originals[item['original']] = data
def raw_json(path): return json.loads(originals[path])

def reconstruct(patch):
    result, path, out, offset = {}, None, [], 0
    for line in patch.decode().splitlines(keepends=True):
        if line.startswith('diff --git '):
            if path is not None:
                out.extend(sources[path].decode().splitlines(keepends=True)[offset:])
                result[path] = ''.join(out).encode()
            path, out, offset = line.split(' b/', 1)[1].strip(), [], 0
            require(path in ['crates/system-services/src/mm_registry.rs', 'crates/sos-kernel/src/boot_generation.rs'], 'patch scope')
            original = sources[path].decode().splitlines(keepends=True)
        elif line.startswith(('index ', '--- ', '+++ ')): continue
        elif line.startswith('@@ '):
            start = int(re.match(r'@@ -(\d+)', line)[1]) - 1
            out.extend(original[offset:start]); offset = start
        elif line.startswith(' '):
            require(original[offset] == line[1:], 'patch context')
            out.append(line[1:]); offset += 1
        elif line.startswith('+'): out.append(line[1:])
        else: raise AssertionError('patch deletion or unsupported line')
    out.extend(original[offset:]); result[path] = ''.join(out).encode()
    return result

variants = {}
for version, patch_name, input_name in [
    ('v1', 'observation-tests.patch', 'observation-test-inputs.json'),
    ('v2', 'observation-tests-v2.patch', 'observation-test-inputs-v2.json'),
    ('v3', 'observation-tests-v3.patch', 'observation-test-inputs-v3.json')]:
    patch = originals[patch_name]; facts = raw_json(input_name)
    require(sha(patch) == facts['patch_sha256'] and facts['base'] == B, 'patch identity')
    variants[version] = reconstruct(patch)
    for path, data in variants[version].items():
        require(sha(data) == facts['sha256'][path], version + ' source')
        require(data.count(b'fn review_bulk_profile_second_request_observation()') == 1, 'one new observation')
for path, data in variants['v3'].items():
    require(gzip.decompress((E / 'final-observation-sources' / (Path(path).name + '.gz')).read_bytes()) == data, 'final source snapshot')

derived = read('actual-tests.json')
require(derived['command_count'] == len(derived['commands']) == 11, 'command count')
names, previous_end = [], None
expected_rc = [0, 0, 0, 0, 0, 0, 101, 101, 101, 0, 0]
expected_selected = [12, 1, 1, 1, 0, 0, None, None, 1, 1, 1]
expected_filtered = [253, 1091, 1091, 1091, 265, 1092, None, None, 265, 1092, 265]
for number, item in enumerate(derived['commands'], 1):
    meta = raw_json('%02d.json' % number)
    require(meta['number'] == item['number'] == number and meta['rc'] == item['rc'] == expected_rc[number - 1], 'command RC')
    require(meta['argv'] == item['argv'] and meta['cwd'] == item['cwd'] and '--locked' in meta['argv'] and '--offline' in meta['argv'], 'actual command')
    require(meta['env']['RUST_MIN_STACK'] == '67108864' and meta['env']['CARGO_TARGET_DIR'].endswith(
            'mm-runtime-audit-owned-cargo' if number <= 6 else 'mm-runtime-audit-observation-owned-cargo'), 'command environment')
    start, end = utc(meta['start_utc']), utc(meta['end_utc'])
    require(start <= end and (previous_end is None or previous_end <= start), 'command ordering')
    previous_end = end
    stdout, stderr = originals[meta['stdout_file']], originals[meta['stderr_file']]
    require(sha(stdout) == meta['stdout_sha256'] and sha(stderr) == meta['stderr_sha256'], 'raw command hash')
    text = stdout.decode(); running = re.findall(r'^running (\d+) tests?$', text, re.M)
    selected = int(running[0]) if running else None
    require(len(running) <= 1 and selected == item['selected'] == expected_selected[number - 1], 'actual selection')
    found = re.findall(r'^test (\S+) \.\.\.', text, re.M)
    require(found == item['names'] == [x['name'] for x in item['declarations']], 'test names')
    result = re.search(r'^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;', text, re.M)
    parsed = dict(status=result[1], passed=int(result[2]), failed=int(result[3]), ignored=int(result[4]), measured=int(result[5]), filtered=int(result[6])) if result else None
    require(parsed == item['result'], 'actual test result')
    if parsed:
        require(parsed['filtered'] == expected_filtered[number - 1] and parsed['ignored'] == parsed['measured'] == 0
                and parsed['passed'] + parsed['failed'] == selected, 'test counts')
    for declaration in item['declarations']:
        version, path = declaration['source_version'], declaration['source']
        data = sources[path] if version == 'baseline' else variants[version][path]
        require(sha(data) == declaration['source_sha256'] and
                data.decode().splitlines()[declaration['line'] - 1].strip() == declaration['declaration'], 'physical test declaration')
    require(re.findall(r'(?:MM|KERNEL)_BULK_PROFILE_DIAGNOSTIC[^\n]+', text) == item['diagnostics'], 'raw diagnostics')
    if number <= 4:
        require(parsed['failed'] == 0 and parsed['passed'] == selected, 'existing correctness tests')
        names.extend(found)
    elif number in [5, 6]: require(parsed['passed'] == parsed['failed'] == 0, 'zero-selection attempt')
    elif number in [7, 8]: require(result is None and b'cannot find macro `println`' in stderr, 'compile failure')
    elif number == 9: require(parsed['failed'] == 1 and b'CapacityExceeded' in stdout + stderr, 'original quota rejection')
    elif number == 10:
        require(parsed['passed'] == 1 and 'distinct_buffers=true same_owner_mapping=true first_deadline=1150 second_deadline=1155 provider_mappings=2' in text, 'kernel observation')
    elif number == 11:
        require(parsed['passed'] == 1 and 'accepted_second_request=true declared_owner_virtual_pages=7 runtime_layouts=2' in text, 'MM observation')
require(len(names) == len(set(names)) == derived['unique_existing_correctness_tests'] == 15 and
        derived['completed_current_behavior_observations'] == 2 and derived['observations_are_not_repairs'], 'test and observation separation')

cleanup = read('cleanup.json')
require(len(cleanup['targets']) == 2 and cleanup['total_removed_kib'] == 1820068, 'cleanup scope')
require(all(x['initially_absent'] and not x['final_exists'] for x in cleanup['targets']), 'owned cleanup')
require(cleanup['preserved_paths_before'] == cleanup['preserved_paths_after'] and
        len(cleanup['preserved_paths_after']) == 16 and all(cleanup['preserved_paths_after'].values()), 'preserved artifacts')
require(utc(cleanup['start_utc']) <= utc(cleanup['end_utc']), 'cleanup timestamps')
archive = read('worktree-archive.json')
require(archive['status'] == 'protected_not_archived' and archive['patches_and_final_sources_preserved'], 'honest archive result')
strict = read('delivery/openspec-strict.json')
require(strict['head'] == B and len(strict['runs']) == 2, 'strict scope')
for change, run in zip(['bulk-profile-single-publication', 'poc-to-target-cutover'], strict['runs']):
    require(run['argv'] == ['openspec', 'validate', change, '--strict'] and run['rc'] == 0
            and utc(run['start_utc']) <= utc(run['end_utc']), 'strict check')
    for stream in ['stdout', 'stderr']:
        require(sha((E / 'delivery' / run[stream + '_file']).read_bytes()) == run[stream + '_sha256'], 'strict output')
docs = read('delivery/final-document-checks.json')
require(docs['row_ids'] == ['R%02d' % n for n in range(1, 19)] and docs['unchecked_tasks'] == 4
        and docs['checked_tasks'] == 0 and not docs['missing_relative_links'], 'final documents')
owned = read('delivery/owned-scope.json')
require(owned['baseline'] == B and len(owned['owned_non_evidence_paths']) == 7 and
        all(p.startswith('openspec/changes/') for p in owned['owned_non_evidence_paths']), 'audit-only scope')
owned_sources = {}
require(set(owned['owned_file_blobs']) == set(owned['owned_non_evidence_paths']), 'owned blob set')
for path, fact in owned['owned_file_blobs'].items():
    data = git('cat-file', 'blob', fact['git_blob'])
    require(len(data) == fact['bytes'] and sha(data) == fact['sha256'], 'owned document blob')
    owned_sources[path] = data
report_path = 'openspec/changes/poc-to-target-cutover/reviews/20261003-mm-system-runtime.md'
tasks_path = 'openspec/changes/bulk-profile-single-publication/tasks.md'
require(re.findall(r'^\| (R\d+) \|', owned_sources[report_path].decode(), re.M) == docs['row_ids'], 'physical report rows')
require(len(re.findall(r'^- \[ \]', owned_sources[tasks_path].decode(), re.M)) == 4 and
        not re.search(r'^- \[[xX]\]', owned_sources[tasks_path].decode(), re.M), 'physical proposed tasks')
for path, digest in docs['input_sha256'].items():
    data = owned_sources[path] if path in owned_sources else (E / 'README.md').read_bytes()
    require(sha(data) == digest, 'final document identity')
for item in read('delivery/shared-index-insertions.json')['entries']:
    base = sources[item['path']].decode()
    expected = base.replace(item['anchor'], item['insertion'] + item['anchor'], 1).encode()
    require(sha(expected) == item['staged_sha256'] and owned_sources[item['path']] == expected
            and item['excluded_external_content_preserved'], 'shared index scope')
whitespace = read('delivery/cached-check.json')
require(whitespace['authored_paths_check_rc'] == 0, 'authored whitespace')
for stream in ['stdout', 'stderr']:
    data = gzip.decompress((E / 'delivery' / ('cached-check.' + stream + '.gz')).read_bytes())
    require(sha(data) == whitespace[stream + '_sha256'], 'whitespace raw output')
for item in whitespace['raw_whitespace_exceptions']:
    data = (R / item['path']).read_bytes()
    require(sha(data) == item['sha256'] and item['path'].endswith(tuple(x['saved'] for x in copies)), 'raw whitespace identity')
print(json.dumps(dict(ok=True, baseline=B, files_verified=len(entries), git_inputs_verified=24,
     commands_verified=11, existing_host_tests=15, current_behavior_observations=2,
     review_rows=18, implementation_changed=False, historical_evidence_only=True), ensure_ascii=False))
