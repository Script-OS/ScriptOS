import datetime, gzip, hashlib, json, pathlib, re, shutil, subprocess

ROOT = pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
BASE = '1d2d4685bdfa3e247ba9655633e3e24a280a23a6'
STAGING = ROOT / 'target/os-review-20261003'
RUNS = STAGING / 'mm-handoff-runs'
EV = ROOT / 'openspec/changes/poc-to-target-cutover/reviews/evidence/mm-handoff-20261003'
OWNED = ROOT / 'target/mm-handoff-audit-owned-cargo'
assert not EV.exists(), 'fresh evidence destination required'
EV.mkdir(parents=True)

def sha(data):
    return hashlib.sha256(data).hexdigest()

def command(argv):
    return subprocess.check_output(argv, cwd=ROOT)

def save_json(path, data):
    (EV / path).write_text(json.dumps(data, ensure_ascii=False, indent=2) + '\n')

assert command(['git', 'rev-parse', 'HEAD']).decode().strip() == BASE
originals = []
for src in sorted(RUNS.rglob('*')):
    if not src.is_file():
        continue
    relative = src.relative_to(RUNS)
    destination = pathlib.Path('runs') / relative
    raw = src.read_bytes()
    if src.suffix == '.stderr':
        destination = pathlib.Path(str(destination) + '.gz')
        saved = gzip.compress(raw, mtime=0)
    else:
        saved = raw
    out = EV / destination
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(saved)
    originals.append({'original': str(relative), 'saved': str(destination), 'bytes': len(raw), 'original_sha256': sha(raw), 'saved_sha256': sha(saved), 'compression': 'gzip' if src.suffix == '.stderr' else None})
for name in ['mm-handoff-test-preflight.md', 'mm-handoff-evidence-inventory.md']:
    shutil.copyfile(STAGING / name, EV / name)
save_json('original-copy-map.json', originals)

baseline = {}
paths = command(['git', 'ls-files', '-z', 'Cargo.toml', 'Cargo.lock', 'crates', 'machines', 'docs', 'openspec/changes/poc-to-target-cutover', 'openspec/changes/boot-precontent-backing-cleanup']).decode().split('\0')
authority = [
    'docs/architecture/execution/startup-and-exit.md',
    'docs/architecture/system-services/memory-service.md',
    'docs/architecture/kernel/address-space-and-memory.md',
    'docs/architecture/index.md',
    'docs/decisions/D113-startcommit-wire.md',
    'docs/decisions/D127-memory-control-authority.md',
    'docs/interfaces/kernel-abi/native-abi-v9.1.md',
    'docs/interfaces/kernel-abi/native-abi-v10.0.md',
    'openspec/changes/poc-to-target-cutover/plan.md',
    'openspec/changes/poc-to-target-cutover/tasks.md',
    'openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md',
    'openspec/changes/poc-to-target-cutover/runtime-memory-admission-design.md',
    'openspec/changes/boot-precontent-backing-cleanup/proposal.md',
    'openspec/changes/boot-precontent-backing-cleanup/design.md',
    'openspec/changes/boot-precontent-backing-cleanup/tasks.md',
]
selected = sorted(set(p for p in paths if p and (p in authority or p in ['Cargo.toml', 'Cargo.lock'] or (p.startswith(('crates/', 'machines/')) and pathlib.Path(p).suffix in ['.rs', '.toml']))))
for path in selected:
    raw = command(['git', 'show', BASE + ':' + path])
    baseline[path] = {'sha256': sha(raw), 'bytes': len(raw), 'git_blob': command(['git', 'rev-parse', BASE + ':' + path]).decode().strip()}
    if path.startswith(('crates/', 'machines/')) or path in ['Cargo.lock', 'Cargo.toml']:
        assert (ROOT / path).read_bytes() == raw, 'code/build input drift: ' + path
save_json('baseline-inputs.json', {'head': BASE, 'inputs': baseline, 'scope': 'tracked Rust/manifests under crates and machines, workspace manifests/lock, selected authority/task inputs'})

slices = [
    ('profile-codec', 'crates/shared/src/boot_memory_import.rs', 15, 52),
    ('profile-capacity', 'crates/shared/src/system_boot.rs', 1609, 1649),
    ('profile-assertions', 'crates/shared/src/system_boot.rs', 3041, 3081),
    ('physical-arena', 'crates/shared/src/boot_private_handoff.rs', 49, 62),
    ('leaf-capacity', 'crates/sos-kernel/src/vm.rs', 78, 92),
    ('old-import-contract', 'docs/architecture/system-services/memory-service.md', 1292, 1386),
    ('d115-retirement', 'docs/decisions/D113-startcommit-wire.md', 40, 70),
    ('startup-retirement', 'docs/architecture/execution/startup-and-exit.md', 1980, 2034),
    ('ready-gates', 'crates/sos-kernel/src/boot_materializer.rs', 5954, 6247),
    ('window-close-recycle', 'crates/sos-kernel/src/boot_import_window.rs', 1369, 1648),
    ('transport-precontent-tail', 'crates/sos-kernel/src/boot_materializer.rs', 9626, 9663),
    ('adapter-cleanup', 'crates/sos-kernel/src/boot_resident_gateway.rs', 1185, 1232),
    ('adapter-release-preflight', 'crates/sos-kernel/src/boot_resident_gateway.rs', 965, 1048),
]
records = []
for label, path, start, end in slices:
    raw = command(['git', 'show', BASE + ':' + path])
    data = b''.join(raw.splitlines(keepends=True)[start - 1:end])
    destination = 'slices/' + label + '.txt'
    (EV / destination).parent.mkdir(exist_ok=True)
    (EV / destination).write_bytes(data)
    records.append({'file': destination, 'source': path, 'start': start, 'end': end, 'sha256': sha(data), 'source_sha256': sha(raw)})
save_json('source-slices.json', records)

tests = []
commands = []
for meta in sorted(RUNS.rglob('*.json')):
    record = json.loads(meta.read_text())
    if not isinstance(record, dict) or not all(k in record for k in ['argv', 'rc', 'stdout_file', 'stderr_file']):
        continue
    stdout = (meta.parent / record['stdout_file']).read_bytes()
    stderr = (meta.parent / record['stderr_file']).read_bytes()
    assert sha(stdout) == record['stdout_sha256'] and sha(stderr) == record['stderr_sha256']
    actual = re.findall(r'^test (\S+) \.\.\. (\w+)$', stdout.decode(), re.M)
    summaries = re.findall(r'^test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;', stdout.decode(), re.M)
    assert record['rc'] == 0 and len(summaries) == 1
    result, passed, failed, ignored, measured, filtered = summaries[0]
    assert result == 'ok' and int(passed) == len(actual) and int(failed) == int(ignored) == int(measured) == 0 and len(actual) > 0
    assert all(status == 'ok' for _, status in actual)
    argv = record['argv']
    assert '--locked' in argv and '--offline' in argv and '--lib' in argv and '--test-threads=1' in argv
    package = argv[argv.index('-p') + 1]
    features = argv[argv.index('--features') + 1]
    assert features == ('formal-c3,c4-memory-import' if package == 'sos-kernel' else 'c4-memory-import')
    assert record['env'] == {'CARGO_TARGET_DIR': str(OWNED), 'RUST_MIN_STACK': '67108864'}
    query = argv[argv.index('--features') + 2]
    if '--exact' in argv:
        assert actual == [(query, 'ok')]
    else:
        assert query == 'boot_memory_import::tests::' and len(actual) == 8 and all(name.startswith(query) for name, _ in actual)
    declarations = []
    for name, status in actual:
        if package == 'sos-kernel':
            source = 'crates/sos-kernel/src/' + name.split('::')[0] + '.rs'
        elif name.startswith('system_boot::'):
            source = 'crates/shared/src/system_boot.rs'
        elif package == 'shared':
            source = 'crates/shared/src/boot_memory_import.rs'
        elif name.startswith('mm_registry::anonymous::'):
            source = 'crates/system-services/src/mm_registry_anonymous_tests.rs'
        else:
            source = 'crates/system-services/src/mm_registry.rs'
        function = name.split('::')[-1]
        lines = command(['git', 'show', BASE + ':' + source]).decode().splitlines()
        matches = [i + 1 for i, line in enumerate(lines) if re.match(r'\s*fn ' + re.escape(function) + r'\(', line)]
        assert len(matches) == 1
        declarations.append({'name': name, 'source': source, 'line': matches[0], 'declaration': lines[matches[0] - 1].strip(), 'source_sha256': baseline[source]['sha256']})
        tests.append(name)
    commands.append({'metadata': 'runs/' + str(meta.relative_to(RUNS)), 'package': package, 'features': features, 'test_count': len(actual), 'passed': len(actual), 'failed': 0, 'ignored': 0, 'declarations': declarations})
assert len(commands) == 20 and len(tests) == 27 and len(set(tests)) == 25
save_json('actual-tests.json', {'commands': commands, 'command_count': len(commands), 'test_executions': len(tests), 'unique_passed': len(set(tests)), 'failed': 0, 'ignored': 0, 'names': sorted(set(tests)), 'repeat_names': sorted(name for name in set(tests) if tests.count(name) > 1)})

preserved = [ROOT / name for name in ['.agent', '.claude', '.codebuddy', '.codex', '.continue', '.cursor', '.gemini', '.github', '.kiro', '.opencode', '.qoder', '.roo', '.trae', '.windsurf']]
preserved += [pathlib.Path('/Users/lordcasser/.codex/worktrees/c4-exit-fixtures/ScriptOS'), ROOT / 'target/c4-audit-20261002/formal-c4.raw']
before = {str(path): path.exists() for path in preserved}
assert all(before.values())
assert json.loads((RUNS / 'pre-run.json').read_text())['owned_target_initially_absent'] is True
assert OWNED.is_dir() and not OWNED.is_symlink()
du = command(['du', '-sk', str(OWNED)])
(EV / 'cleanup-du-before.txt').write_bytes(du)
(EV / 'cleanup-disk-before.txt').write_bytes(command(['df', '-h', str(ROOT)]))
assert int(du.split()[0]) == 967564
cleanup_start = datetime.datetime.now(datetime.timezone.utc).isoformat()
shutil.rmtree(OWNED)
cleanup_end = datetime.datetime.now(datetime.timezone.utc).isoformat()
after = {str(path): path.exists() for path in preserved}
assert not OWNED.exists() and before == after
(EV / 'cleanup-disk-after.txt').write_bytes(command(['df', '-h', str(ROOT)]))
save_json('cleanup.json', {'owned_target': str(OWNED), 'initially_absent': True, 'before_kib': 967564, 'start_utc': cleanup_start, 'end_utc': cleanup_end, 'operation': 'shutil.rmtree exact owned path; no symlink traversal', 'final_exists': OWNED.exists(), 'preserved_paths_before': before, 'preserved_paths_after': after})
save_json('root-state.json', {'baseline_head': BASE, 'head_after_host_and_before_delivery': command(['git', 'rev-parse', 'HEAD']).decode().strip(), 'status_after_host_and_during_document_delivery': command(['git', 'status', '--short']).decode(), 'all_tracked_code_build_inputs_equal_baseline': True, 'new_raw_elf_qemu_cross_signing': False, 'scope_note': 'Only audit evidence and PROPOSED OpenSpec text; existing fourteen untracked directories retained.'})
shutil.copyfile(STAGING / 'prepare-mm-handoff-evidence.py', EV / 'prepare-evidence.py')
print(json.dumps({'evidence': str(EV), 'copied_original_files': len(originals), 'baseline_inputs': len(baseline), 'source_slices': len(records), 'command_count': 20, 'test_executions': 27, 'unique_passed': 25, 'owned_removed_kib': 967564}, ensure_ascii=False))
