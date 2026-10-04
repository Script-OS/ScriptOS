"""Read-only archive verification. Requires only this evidence directory and Python stdlib."""
import hashlib, json, pathlib, re, tarfile

E = pathlib.Path(__file__).resolve().parent
sha = lambda raw: hashlib.sha256(raw).hexdigest()
manifest = json.loads((E / 'manifest.json').read_text())
archive = E / manifest['archive']['path']
assert archive.stat().st_size == manifest['archive']['bytes']
assert sha(archive.read_bytes()) == manifest['archive']['sha256']
with tarfile.open(archive, 'r:gz') as tar:
    entries = tar.getmembers()
    assert all(m.isfile() and not m.name.startswith('/') and '..' not in pathlib.PurePosixPath(m.name).parts for m in entries)
    assert len(entries) == len({m.name for m in entries}) == len(manifest['members'])
    data = {m.name: tar.extractfile(m).read() for m in entries}
assert set(data) == {m['path'] for m in manifest['members']}
for item in manifest['members']:
    assert len(data[item['path']]) == item['bytes'] and sha(data[item['path']]) == item['sha256']
source = json.loads(data['host/source.json'])
assert len(source['files']) == 570 and len({x['path'] for x in source['files']}) == 570
for item in source['files']:
    raw = data['source/' + item['path']]
    assert len(raw) == item['bytes'] and sha(raw) == item['sha256']
assert 'source/targets/scriptos-rv64.json' in data and len([x for x in data if x.startswith('source/')]) == 571
reconciliation = json.loads(data['inventory/reconciliation.json'])
assert reconciliation['record_count'] == 64 and reconciliation['unique_revision_paths'] == 60
host = json.loads(data['host/observations/commands.json'])
identities, executions, suite_counts = set(), 0, []
targets = {'01-runtime-native-default': ('runtime-native','lib'), '02-shared-kernel-abi': ('shared','lib'),
    '03-runtime-native-c4': ('runtime-native','lib'), '04-system-services-lib-retry': ('scriptos-system-services','lib'),
    '05-scriptos-pm-bin': ('scriptos-system-services','scriptos-pm')}
for run in host['test_runs']:
    assert run['returncode'] == 0
    output = data['host/observations/' + run['stdout_file']].decode()
    names = re.findall(r'^test (\S+?)(?: - should panic)? \.\.\. ok$', output, re.M)
    counts = re.findall(r'^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;', output, re.M)
    assert len(counts) == 1 and len(names) == int(counts[0][0]) and counts[0][1:] == ('0','0')
    package, target = targets[run['name']]
    identities.update((package,target,name) for name in names)
    executions += len(names); suite_counts.append(len(names))
assert suite_counts == [15,39,34,207,7] and executions == 302 and len(identities) == 287
assert host['historic_host54']['covered_now'] == 54 and not host['historic_host54']['missing_now']
assert [c['returncode'] for c in host['commands']] == [0,0,0,101,0,0]
compile_commands = json.loads(data['target-check/commands.json'])
fixture_commands = {c['label']: c for c in compile_commands if c['label'] in ['raw-safe','anonymous-safe','raw-legal','pure-constructor']}
assert fixture_commands['raw-safe']['returncode'] == 101
for name in ['anonymous-safe','raw-legal','pure-constructor']:
    assert fixture_commands[name]['returncode'] == 0
messages = [json.loads(line) for line in data['target-check/raw-safe.stdout'].splitlines() if line.startswith(b'{')]
errors = [m['message'] for m in messages if m.get('reason') == 'compiler-message' and m['message'].get('level') == 'error']
assert len(errors) == 1 and errors[0]['code']['code'] == 'E0133'
assert any(s['is_primary'] and s['file_name'] == 'raw-safe/src/lib.rs' and s['line_start'] == 5 for s in errors[0]['spans'])
assert b'#![forbid(unsafe_code)]' in data['target-check/anonymous-safe/src/lib.rs']
assert b'client.poll()' in data['target-check/anonymous-safe/src/lib.rs']
formal = json.loads(data['formal-callers/artifacts.json'])
builds = json.loads(data['formal-callers/commands.json'])
assert len(builds) == 10 and all(c['returncode'] == 0 for c in builds)
expected = {'scriptos-native-contract-probe','scriptos-pm','scriptos-mm','scriptos-audit','scriptos-block','scriptos-rng',
    'scriptos-raw-store','scriptos-entropy','scriptos-package','scriptos-identity','scriptos-credential','scriptos-assembler'}
assert {a['binary'] for a in formal['artifacts']} == expected
for item in formal['artifacts']:
    raw = data['formal-callers/' + item['file']]
    assert len(raw) == item['bytes'] and sha(raw) == item['sha256'] and raw[:5] == b'\x7fELF\x02'
assert not any(formal[k] for k in ['full_formal_gate','profile_generation','signing','qemu'])
print(json.dumps(dict(verified_members=len(data),repository_inputs=571,inventory_records=64,unique_revision_paths=60,
    host_executions=executions,unique_host_identities=len(identities),historic_host54=54,compile_only_fixtures=4,
    real_elf_count=12,fixture_execution=False,profile_generation=False,full_formal_gate=False,signing=False,qemu=False),sort_keys=True))
