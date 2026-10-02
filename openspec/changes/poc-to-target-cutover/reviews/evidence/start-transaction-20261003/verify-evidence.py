#!/usr/bin/env python3
"""Read-only verification of the preserved ordinary Start audit evidence."""
from pathlib import Path
import ast, datetime, hashlib, json, re, subprocess

DST = Path(__file__).resolve().parent
ROOT = DST.parents[5]
M = json.loads((DST / 'manifest.json').read_text())
sha = lambda b: hashlib.sha256(b).hexdigest()
blob = lambda p: subprocess.check_output(['git', 'show', f"{M['baseline']}:{p}"], cwd=ROOT)
facts = {x['path']: x for x in M['files']}
assert set(facts) == {str(p.relative_to(DST)) for p in DST.rglob('*') if p.is_file() and p.name != 'manifest.json'}
for name, fact in facts.items():
    raw = (DST / name).read_bytes()
    assert len(raw) == fact['bytes'] and sha(raw) == fact['sha256'], name
for fact in M['unchanged_inputs']:
    raw = (ROOT / fact['path']).read_bytes()
    assert raw == blob(fact['path']), fact['path']
    assert len(raw) == fact['bytes'] and sha(raw) == fact['sha256']
inventory = (DST / 'start-transaction-evidence-inventory.md').read_text()
for path, digest in re.findall(r'\| `([^`]+\.(?:rs|md))` \| `([0-9a-f]{64})` \|', inventory):
    assert sha(blob(path)) == digest, path
hashes = lambda group, name: {p: h for h, p in re.findall(r'^([0-9a-f]{64})  (.+)$', (DST / group / name).read_text(), re.M)}
before = hashes('baseline', 'hashes-before.txt')
assert before == hashes('baseline', 'hashes-after.txt') and len(before) == 5
for p, h in before.items():
    assert sha(blob(p)) == h
for name in ['before-state.txt', 'after-state.txt']:
    raw = (DST / 'baseline' / name).read_text()
    assert M['baseline'] in raw and 'unstaged_diff_rc=0' in raw and 'index_diff_rc=0' in raw

declarations = set()
for module in ['lifecycle', 'capability', 'ipc_core', 'boot_generation']:
    source = (ROOT / f'crates/sos-kernel/src/{module}.rs').read_text()
    names = re.findall(r'#\[test\]\s*(?:#\[[^\n]+\]\s*)*fn\s+(\w+)\s*\(', source)
    declarations.update(f'{module}::tests::{name}' for name in names)
unique, executions = set(), 0
base_commands = [x for x in M['commands'] if x['group'] == 'baseline']
obs_commands = [x for x in M['commands'] if x['group'] == 'observation']
assert len(base_commands) == 29 and len(obs_commands) == 1
for command in M['commands']:
    prefix = DST / command['group'] / command['prefix']
    out, meta = prefix.with_suffix('.stdout').read_text(), prefix.with_suffix('.meta').read_text()
    names = re.findall(r'^test (\S+) \.\.\. ok$', out, re.M)
    result = re.search(r'test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; (\d+) filtered out;', out)
    assert result and list(map(int, result.groups())) == [command['passed'], command['filtered']]
    assert names == command['names'] and len(names) == len(set(names)) == command['passed'] > 0
    argv = ast.literal_eval(re.search(r'^argv=(.+)$', meta, re.M)[1])
    assert argv == command['argv'] and command['rc'] == 0 and 'rc=0\n' in meta
    assert '--lib' in argv and argv[argv.index('--features') + 1] == 'c4-memory-import'
    assert 'RUST_MIN_STACK=67108864' in meta
    cache = M['owned_cargo_targets'][command['group'] == 'observation']
    assert str(ROOT / cache) in meta
    times = [datetime.datetime.fromisoformat(re.search(rf'^{key}=(.+)$', meta, re.M)[1].replace('Z', '+00:00')) for key in ['start_utc', 'end_utc']]
    assert times[1] >= times[0]
    assert 'panicked at' not in prefix.with_suffix('.stderr').read_text()
    if command['group'] == 'baseline':
        selected = argv[argv.index('--features') + 2]
        assert set(names) == {n for n in declarations if selected in n}, selected
        unique.update(names)
        executions += len(names)
assert len(unique) == M['baseline_host_tests_unique'] == 48
assert executions == M['baseline_host_test_executions'] == 51
assert set((DST / 'baseline/unique-actual-test-names.txt').read_text().splitlines()) == unique
assert all(f'lifecycle::tests::{n}' in unique for n in ['formal_route_launch_transaction_end_to_end', 'formal_route_rejects_noncanonical_start_attempts_before_mutation', 'formal_route_close_start_permit_pre_and_post_commit'])

patch = (DST / 'observation/start-stack-observation.patch').read_text()
assert patch.count('diff --git ') == 1
assert '+++ b/crates/sos-kernel/src/lifecycle.rs\n' in patch
assert '102\t0\tcrates/sos-kernel/src/lifecycle.rs' in (DST / 'observation/numstat.txt').read_text()
assert not re.search(r'^-(?!--)', patch, re.M)
old = blob('crates/sos-kernel/src/lifecycle.rs').decode().splitlines(keepends=True)
rebuilt, cursor, added = [], 0, []
lines = patch.splitlines(keepends=True)
for i, line in enumerate(lines):
    match = re.match(r'@@ -(\d+),(\d+) \+(\d+),(\d+) @@', line)
    if not match:
        continue
    start, old_count, _, new_count = map(int, match.groups())
    assert start - 1 >= cursor
    rebuilt.extend(old[cursor:start - 1]); cursor = start - 1
    consumed, produced = 0, 0
    for item in lines[i + 1:]:
        if item.startswith('@@ ') or item.startswith('diff --git '):
            break
        if item.startswith(' '):
            assert old[cursor] == item[1:]
            rebuilt.append(item[1:]); cursor += 1; consumed += 1; produced += 1
        elif item.startswith('+'):
            rebuilt.append(item[1:]); added.append(item[1:]); produced += 1
        else:
            raise AssertionError('unexpected patch line')
    assert consumed == old_count and produced == new_count
rebuilt.extend(old[cursor:])
after = hashes('observation', 'hashes-after.txt')
obs_hash_rows = re.findall(r'^([0-9a-f]{64})  (\S+)  source=(\S+)$', (DST / 'observation/hashes-before.txt').read_text(), re.M)
obs_before = {p: h for h, p, source in obs_hash_rows if source == 'HEAD-baseline'}
obs_pre_run = {p: h for h, p, source in obs_hash_rows if source == 'worktree-before-tests'}
assert obs_before == before
assert obs_pre_run == after and len(obs_hash_rows) == 10
assert {p for p in before if before[p] != after[p]} == {'crates/sos-kernel/src/lifecycle.rs'}
assert sha(''.join(rebuilt).encode()) == after['crates/sos-kernel/src/lifecycle.rs']
added_text = ''.join(added)
assert len(added) == 102
assert all(name in declarations for name in unique)
assert {f'lifecycle::tests::{n}' for n in re.findall(r'#\[test\]\s*fn\s+(\w+)\s*\(', added_text)} == set(obs_commands[0]['names'])
assert 'NoopPublication' in added_text and 'FakeObjects' in added_text
assert old.index(next(line for line in old if 'mod tests {' in line)) < int(re.search(r'@@ -(\d+)', patch)[1]) - 1

task = json.loads((DST / 'task-input.json').read_text())
plan = blob('openspec/changes/poc-to-target-cutover/plan.md')
assert task['baseline'] == M['baseline'] and task['plan_sha256'] == sha(plan)
snippet = ''.join(plan.decode().splitlines(keepends=True)[task['first_line'] - 1:task['last_line']])
assert snippet == task['text'] and sha(snippet.encode()) == task['sha256']
assert snippet in (ROOT / 'openspec/changes/poc-to-target-cutover/plan.md').read_text()
assert snippet.startswith('### LIFE-1 ') and 'absolute-deadline 等号边界' in snippet
for group, size, cache in zip(['baseline', 'observation'], [754112, 755160], M['owned_cargo_targets']):
    cleanup = (DST / group / 'cleanup-result.txt').read_text()
    assert 'remove_rc=0' in cleanup and 'exists=False' in cleanup
    assert str(size) in (DST / group / 'cleanup-du.txt').read_text()
    assert not (ROOT / cache).exists()
assert M['observation_tests'] == 2 and M['implementation_repairs'] == 0 and M['hardware_executed'] is False
delivery = json.loads((DST / 'delivery-checks.json').read_text())
assert delivery['status'] == 'passed within explicit raw-byte exclusions'
assert delivery['local_links']['broken'] == []
assert all(x['rc'] == 0 for x in delivery['openspec_strict'])
assert delivery['scoped_diff_check']['rc'] == 0
archive = json.loads((DST / 'worktree-archive.json').read_text())
assert archive['archived_attachment'] is True and archive['checkout_absent'] is True
print(json.dumps({'evidence_files': len(facts), 'unchanged_inputs': len(M['unchanged_inputs']), 'commands': len(M['commands']), 'existing_host_tests_unique': len(unique), 'existing_test_executions': executions, 'wrong_current_behavior_observations': 2, 'stderr_panics': 0, 'implementation_repairs': 0, 'hardware_executed': False, 'owned_caches_absent': True, 'review_worktree_archived': True}))
