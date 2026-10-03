import datetime, gzip, hashlib, json, pathlib, re, shutil, subprocess

ROOT = pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
BASE = '97f75de53c3f031a45dcbeb44e1a8cbebe27ac0a'
STAGE = ROOT / 'target/os-review-20261003/mm-core-runs'
HARNESS = ROOT / 'target/os-review-20261003/mm-core-harness'
EV = ROOT / 'openspec/changes/poc-to-target-cutover/reviews/evidence/mm-core-20261003'
OWNED = ROOT / 'target/mm-core-audit-owned-cargo'

def sha(data): return hashlib.sha256(data).hexdigest()
def save(name, value):
    path = EV / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n')
def git(*args): return subprocess.check_output(['git', *args], cwd=ROOT)
def blob(path): return git('show', BASE + ':' + path)

assert git('rev-parse', 'HEAD').decode().strip() == BASE
assert git('diff', '--cached', '--name-only') == b''
assert not EV.exists()
EV.mkdir(parents=True)
copy_map = []
for path in sorted(STAGE.rglob('*')):
    if not path.is_file(): continue
    raw = path.read_bytes()
    relative = 'runs/' + str(path.relative_to(STAGE))
    compressed = path.suffix == '.stderr'
    saved = relative + ('.gz' if compressed else '')
    dest = EV / saved
    dest.parent.mkdir(parents=True, exist_ok=True)
    data = gzip.compress(raw, mtime=0) if compressed else raw
    dest.write_bytes(data)
    copy_map.append({'original': str(path.relative_to(STAGE)), 'saved': saved, 'bytes': len(raw), 'original_sha256': sha(raw), 'saved_sha256': sha(data), 'compression': 'gzip' if compressed else 'none'})
save('original-copy-map.json', copy_map)
for path in sorted(HARNESS.rglob('*')):
    if path.is_file():
        dest = EV / 'harness' / path.relative_to(HARNESS)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(path.read_bytes())
inventory = ROOT / 'target/os-review-20261003/mm-runtime-coverage-inventory.md'
(EV / inventory.name).write_bytes(inventory.read_bytes())

paths = [p for p in git('ls-files', '-z', '--', 'crates', 'machines', 'Cargo.toml', 'Cargo.lock').decode().rstrip('\0').split('\0') if p.endswith('.rs') or pathlib.Path(p).name in ('Cargo.toml', 'Cargo.lock')]
paths += ['docs/architecture/system-services/memory-service.md', 'docs/roadmap/milestones/m1.md', 'openspec/changes/poc-to-target-cutover/plan.md', 'openspec/changes/poc-to-target-cutover/tasks.md', 'openspec/changes/README.md']
inputs = {}
for path in paths:
    data = blob(path)
    if path.startswith(('crates/', 'machines/')) or path in ('Cargo.toml', 'Cargo.lock') or path.startswith('docs/'):
        assert (ROOT / path).read_bytes() == data, path
    inputs[path] = {'sha256': sha(data), 'bytes': len(data), 'git_blob': git('rev-parse', BASE + ':' + path).decode().strip()}
save('baseline-inputs.json', {'head': BASE, 'inputs': inputs})

slices = []
specs = [('core-intro', 'crates/system-services/src/mm_core.rs', 1, 146), ('candidate-transition', 'crates/system-services/src/mm_core.rs', 255, 351), ('object-range', 'crates/system-services/src/mm_core.rs', 419, 548), ('materialization', 'crates/system-services/src/mm_core.rs', 559, 699), ('stack', 'crates/system-services/src/mm_core.rs', 733, 900), ('host-kernel-loop', 'crates/sos-kernel/src/fault.rs', 18529, 18626), ('memory-contract', 'docs/architecture/system-services/memory-service.md', 171, 265)]
for name, source, start, end in specs:
    source_data = blob(source)
    data = b''.join(source_data.splitlines(keepends=True)[start - 1:end])
    saved = 'slices/' + name + '.txt'
    (EV / saved).parent.mkdir(exist_ok=True)
    (EV / saved).write_bytes(data)
    slices.append({'source': source, 'source_sha256': sha(source_data), 'start': start, 'end': end, 'file': saved, 'sha256': sha(data)})
save('source-slices.json', slices)

pre = json.loads((STAGE / 'pre-run.json').read_text())
post = json.loads((STAGE / 'post-run.json').read_text())
for path, digest in pre['source_sha256_before'].items():
    if digest is None:
        assert path == 'target/os-review-20261003/mm-core-harness/Cargo.lock'
    else:
        assert digest == post['source_sha256_after'][path] == sha((ROOT / path).read_bytes()), path
for path, digest in post['source_sha256_after'].items():
    assert sha((ROOT / path).read_bytes()) == digest

commands = []
names = []
for n in range(1, 6):
    meta = json.loads((STAGE / f'{n:02}.json').read_text())
    stdout = (STAGE / meta['stdout_file']).read_bytes()
    stderr = (STAGE / meta['stderr_file']).read_bytes()
    assert meta['rc'] == 0 and sha(stdout) == meta['stdout_sha256'] and sha(stderr) == meta['stderr_sha256']
    assert meta['cwd'] == str(ROOT) and meta['env'] == {'CARGO_TARGET_DIR': str(OWNED), 'RUST_MIN_STACK': '67108864'}
    tests = re.findall(r'^test (\S+) \.\.\. (\w+)$', stdout.decode(), re.M)
    observations = [json.loads(line) for line in stdout.decode().splitlines() if line.startswith('{')]
    declarations = []
    for name, status in tests:
        assert status == 'ok'
        source = 'crates/system-services/src/mm_core.rs' if n == 2 else 'crates/sos-kernel/src/fault.rs'
        lines = blob(source).decode().splitlines()
        matches = [(i + 1, line.strip()) for i, line in enumerate(lines) if re.match(r'\s*fn ' + re.escape(name.split('::')[-1]) + r'\(', line)]
        assert len(matches) == 1, name
        declarations.append({'name': name, 'source': source, 'source_sha256': inputs[source]['sha256'], 'line': matches[0][0], 'declaration': matches[0][1]})
        names.append(name)
    assert len(tests) == ({2: 14, 5: 1}.get(n, 0))
    if n in (3, 4):
        assert [x['case'] for x in observations] == ['preserve_split_sum', 'resident_split_sum']
        assert stderr.count(b'panicked at ') == 2 and b'mm_core.rs:137:14' in stderr and b'mm_core.rs:143:14' in stderr
        for observation in observations:
            assert observation['observed'] == 'panic' and observation['expected'] == 'Err(OverCommitted)' and observation['ledger_unchanged'] is True and observation['source_state_unchanged'] is True
    else: assert not observations
    commands.append({'metadata': f'runs/{n:02}.json', 'test_count': len(tests), 'declarations': declarations, 'observations': observations})
assert len(names) == len(set(names)) == 15
save('actual-tests.json', {'command_count': 5, 'commands': commands, 'unique_passed': 15, 'names': sorted(names), 'failed': 0, 'ignored': 0, 'diagnostic_observations': 4, 'observations_are_not_tests_or_repairs': True})

concurrent = git('diff', '--name-only').decode().splitlines()
save('concurrent-work-preserved.json', {'utc': datetime.datetime.now(datetime.timezone.utc).isoformat(), 'tracked_paths_excluded': concurrent, 'working_sha256': {p: sha((ROOT / p).read_bytes()) for p in concurrent}, 'untracked_openspec_paths_excluded': git('ls-files', '--others', '--exclude-standard', '--', 'openspec/changes').decode().splitlines(), 'note': 'New proposal/report/evidence of this audit will be selected separately; existing M1 changes are preserved.'})

preserved = [ROOT / p for p in ('.agent', '.claude', '.codebuddy', '.codex', '.continue', '.cursor', '.gemini', '.github', '.kiro', '.opencode', '.qoder', '.roo', '.trae', '.windsurf')]
preserved += [pathlib.Path('/Users/lordcasser/.codex/worktrees/c4-exit-fixtures/ScriptOS'), ROOT / 'target/c4-audit-20261002/formal-c4.raw']
before = {str(p): p.exists() for p in preserved}
assert all(before.values()) and pre['target_absent'] is True and OWNED.is_dir() and not OWNED.is_symlink()
du = subprocess.check_output(['du', '-sk', str(OWNED)])
(EV / 'cleanup-du-before.txt').write_bytes(du)
(EV / 'cleanup-disk-before.txt').write_bytes(subprocess.check_output(['df', '-h', str(ROOT)]))
start = datetime.datetime.now(datetime.timezone.utc).isoformat()
shutil.rmtree(OWNED)
end = datetime.datetime.now(datetime.timezone.utc).isoformat()
after = {str(p): p.exists() for p in preserved}
assert before == after and not OWNED.exists()
(EV / 'cleanup-disk-after.txt').write_bytes(subprocess.check_output(['df', '-h', str(ROOT)]))
save('cleanup.json', {'owned_target': str(OWNED), 'initially_absent': True, 'before_kib': int(du.split()[0]), 'previous_agent_observation_kib': 807764, 'start_utc': start, 'end_utc': end, 'final_exists': False, 'preserved_paths_before': before, 'preserved_paths_after': after, 'operation': 'shutil.rmtree only exact owned target after evidence and input verification'})
(EV / 'prepare-evidence.py').write_bytes(pathlib.Path(__file__).read_bytes())
print(json.dumps({'baseline': BASE, 'original_files_preserved': len(copy_map), 'baseline_inputs': len(inputs), 'source_slices': len(slices), 'commands': 5, 'unique_tests_passed': 15, 'diagnostic_observations': 4, 'owned_cache_removed_kib': int(du.split()[0]), 'concurrent_work_preserved': True}))
