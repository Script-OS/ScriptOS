import hashlib, json, pathlib, re, sys, tarfile

E = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(__file__).resolve().parents[6]
def sha(raw): return hashlib.sha256(raw).hexdigest()
m = json.loads((E / 'manifest.json').read_text())
blob = (E / 'bundle.tar.gz').read_bytes()
assert len(blob) == m['archive']['bytes'] and sha(blob) == m['archive']['sha256']
with tarfile.open(E / 'bundle.tar.gz', 'r:gz') as archive:
    records = {r['name']: r for r in m['members']}; names = archive.getnames()
    assert len(records) == len(m['members']) == len(names) == len(set(names)) and set(names) == set(records)
    def read(name): return archive.extractfile(name).read()
    def data(name): return json.loads(read(name))
    for name in names:
        assert not name.startswith('/') and '..' not in pathlib.PurePosixPath(name).parts
        raw = read(name); r = records[name]
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256'], name
    source = data('host/source.json')
    assert source['source_count'] == len(source['files']) == 554 and source['vm_matches_45b0d3fd']
    for r in source['files']:
        raw = read('baseline/' + r['path'])
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    extra = data('formal/additional-inputs.json'); assert len(extra['files']) == 1
    for r in extra['files']:
        raw = read('additional-inputs/' + r['path'])
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    commands = data('host/commands.json')
    assert [r['returncode'] for r in commands if r['expected_passed'] is None] == [0, 0]
    tests = []
    for r in commands:
        if r['expected_passed'] is None: continue
        raw = read('host/' + r['name'] + '.stdout'); n = r['expected_passed']
        assert r['returncode'] == 0 and f'{n} passed; 0 failed;'.encode() in raw
        observed = re.findall(rb'^test (\S+) \.\.\. ok$', raw, flags=re.M)
        assert len(observed) == n and [t.decode() for t in observed] == r['passed_tests']
        tests.extend(observed)
    assert len(tests) == 151 and len(set(tests)) == 86
    assert [r['expected_passed'] for r in commands if r['expected_passed'] is not None] == [65, 71, 15]
    inventory = data('inventory/inventory.json')
    assert inventory['task_counts'] == {'original_tasks_checked': 8, 'original_tasks_unchecked': 0,
        'followup_R_checked': 4, 'followup_R_unchecked': 0}
    for r in inventory['frozen_baseline_inputs']:
        raw = read('inventory/' + r['frozen_copy'])
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    recipe = data('inventory/formal-recipe.json')
    for r in recipe['frozen_inputs']:
        raw = read('inventory/' + r['frozen_copy'])
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    elf = data('formal/elf.json'); raw = read('formal/kernel.elf')
    assert len(raw) == elf['bytes'] == 2451984 and sha(raw) == elf['sha256']
    assert data('formal/build.json')['returncode'] == 0
    checks = data('formal/checks.json')
    assert checks['elf_sha256'] == elf['sha256'] and checks['entry_prefix_gate']
    assert checks['bootstrap_call_depth_bytes'] == 63184 and checks['bootstrap_limit_bytes'] == 65536
    boot = read('formal/bootstrap-depth.stdout').decode().splitlines()[0].split()
    assert boot == ['OK', '_start', '63184']
    s1 = [line.split() for line in read('formal/s1-depth.stdout').decode().splitlines()]
    assert len(s1) == 51 and all(row[0] == 'OK' and int(row[2]) <= 507904 for row in s1)
    assert [row[1] for row in s1] == recipe['call_graph_and_depth']['s1_roots']
    maximum = max(s1, key=lambda row: int(row[2]))
    assert maximum == ['OK', 'formal_progress_generation_exit_rust', '425232']
    assert checks['s1_root_count'] == 51 and checks['s1_maximum_call_depth_bytes'] == 425232
    assert sorted(checks['helper_frames'].values()) == [608, 4208]
    formal_commands = data('formal/checks-commands.json')
    assert len(formal_commands) == 23 and all(r['returncode'] == r['expected_returncode'] for r in formal_commands)
    assert [r['name'] for r in formal_commands if r['returncode'] == 1] == ['fixture-depth-cycles', 'fixture-depth-unknown']
    assert len(checks['checker_fixtures']) == 6
    for r in checks['packaging']['artifacts']:
        raw = read('formal/' + r['path'])
        assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    assert [r['bytes'] for r in checks['packaging']['artifacts']] == [448, 26763264]
    strict = data('validation/strict-summary.json')
    assert len(strict) == 2 and all(r['returncode'] == 0 for r in strict)
    assert not checks['full_formal_gate'] and not checks['signing'] and not checks['qemu']
if '--current' in sys.argv:
    pub = json.loads((E / 'publication.json').read_text())
    for path, r in pub['owned_documents'].items():
        assert sha((ROOT / path).read_bytes()) == r['sha256'], path
    for path, nav in pub['navigation'].items():
        text = (ROOT / path).read_text()
        assert all(text.count(r['new']) == 1 for r in nav.get('replacements', [])), path
        assert all(text.count(r['text']) == 1 for r in nav['insertions']), path
print('Verified all archive hashes, 555 source inputs, host 151/86, complete ELF and stack/51-root/packaging witnesses, six checker fixtures and two strict' + (' + current owned report/navigation' if '--current' in sys.argv else ''))
