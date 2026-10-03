import datetime, hashlib, json, pathlib, shutil, subprocess
ROOT = pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
BASE = '1d2d4685bdfa3e247ba9655633e3e24a280a23a6'
EV = ROOT / 'openspec/changes/poc-to-target-cutover/reviews/evidence/mm-handoff-20261003'
OWNED = ROOT / 'target/mm-handoff-audit-owned-cargo'
STAGING = ROOT / 'target/os-review-20261003'
def cmd(argv): return subprocess.check_output(argv, cwd=ROOT)
def save(path, value): (EV/path).write_text(json.dumps(value, ensure_ascii=False, indent=2)+'\n')
assert cmd(['git', 'rev-parse', 'HEAD']).decode().strip() == BASE
(EV/'preparation').mkdir(exist_ok=True)
shutil.copyfile(STAGING/'prepare-mm-handoff-evidence.py', EV/'prepare-evidence.py')
shutil.copyfile(EV/'cleanup-du-before.txt', EV/'preparation/initial-root-du.txt')
shutil.copyfile(EV/'cleanup-disk-before.txt', EV/'preparation/initial-root-disk.txt')
save('preparation/initial-tool-result.json', {
    'kind': 'functions exec_command/write_stdin reported output; not a Cargo/test result',
    'exit_code': 1,
    'output': 'Traceback (most recent call last):\n  File "/Users/lordcasser/workspace/projects/ScriptOS/target/os-review-20261003/prepare-mm-handoff-evidence.py", line 151, in <module>\n    assert int(du.split()[0]) == 967564\n           ^^^^^^^^^^^^^^^^^^^^^^^^^^^^\nAssertionError\n',
    'cause': 'A previous agent du measurement was incorrectly required to equal a later root measurement; no deletion was reached.',
    'correction': 'Resume reads current du as an observation; it verifies exact ownership/path, initial absence, source identity and preserved paths before deletion.'
})
provenance = json.loads((EV/'baseline-inputs.json').read_text())
for path, data in provenance['inputs'].items():
    if path.startswith(('crates/', 'machines/')) or path in ['Cargo.lock', 'Cargo.toml']:
        assert hashlib.sha256((ROOT/path).read_bytes()).hexdigest() == data['sha256']
assert json.loads((EV/'actual-tests.json').read_text())['unique_passed'] == 25
preserved = [ROOT/name for name in ['.agent', '.claude', '.codebuddy', '.codex', '.continue', '.cursor', '.gemini', '.github', '.kiro', '.opencode', '.qoder', '.roo', '.trae', '.windsurf']]
preserved += [pathlib.Path('/Users/lordcasser/.codex/worktrees/c4-exit-fixtures/ScriptOS'), ROOT/'target/c4-audit-20261002/formal-c4.raw']
before = {str(path): path.exists() for path in preserved}
assert all(before.values())
assert json.loads((EV/'runs/pre-run.json').read_text())['owned_target_initially_absent'] is True
assert OWNED.is_dir() and not OWNED.is_symlink()
du = cmd(['du', '-sk', str(OWNED)])
observed_kib = int(du.split()[0])
assert observed_kib > 0
(EV/'cleanup-du-before.txt').write_bytes(du)
(EV/'cleanup-disk-before.txt').write_bytes(cmd(['df', '-h', str(ROOT)]))
start = datetime.datetime.now(datetime.timezone.utc).isoformat()
shutil.rmtree(OWNED)
end = datetime.datetime.now(datetime.timezone.utc).isoformat()
after = {str(path): path.exists() for path in preserved}
assert not OWNED.exists() and before == after
(EV/'cleanup-disk-after.txt').write_bytes(cmd(['df', '-h', str(ROOT)]))
save('cleanup.json', {'owned_target': str(OWNED), 'initially_absent': True, 'before_kib': observed_kib, 'previous_agent_observation_kib': 967564, 'start_utc': start, 'end_utc': end, 'operation': 'shutil.rmtree exact owned path; no symlink traversal', 'final_exists': False, 'preserved_paths_before': before, 'preserved_paths_after': after})
save('root-state.json', {'baseline_head': BASE, 'head_after_host_and_before_delivery': cmd(['git', 'rev-parse', 'HEAD']).decode().strip(), 'status_after_host_and_during_document_delivery': cmd(['git', 'status', '--short']).decode(), 'all_tracked_code_build_inputs_equal_baseline': True, 'new_raw_elf_qemu_cross_signing': False, 'scope_note': 'Only audit evidence and PROPOSED OpenSpec text; existing fourteen untracked directories retained.'})
shutil.copyfile(STAGING/'resume-mm-handoff-cleanup.py', EV/'resume-cleanup.py')
print(json.dumps({'root_cleanup_kib': observed_kib, 'initial_root_du_kib': 967300, 'owned_final_exists': OWNED.exists(), 'preserved_paths': len(after), 'commands': 20, 'executions': 27, 'unique_passed': 25}))
