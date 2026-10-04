import hashlib, json, pathlib, re, sys, tarfile
E = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(__file__).resolve().parents[6]
def sha(raw): return hashlib.sha256(raw).hexdigest()
m = json.loads((E / 'manifest.json').read_text()); blob = (E / 'bundle.tar.gz').read_bytes()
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
    assert source['source_count'] == len(source['files']) == 565 and source['four_fix_sources_match']
    assert sum(r['kind'] == 'existing_include_bytes_fixture' for r in source['files']) == 11
    for r in source['files']:
        raw = read('baseline/' + r['path']); assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    extra = data('formal/additional-input.json'); raw = read('additional-input/' + extra['path'])
    assert len(raw) == extra['bytes'] and sha(raw) == extra['sha256']
    commands = data('host/commands.json')
    assert [r['returncode'] for r in commands if r['expected_passed'] is None] == [0, 0, 0]
    tests = []
    for r in commands:
        if r['expected_passed'] is None: continue
        raw = read('host/' + r['name'] + '.stdout'); n = r['expected_passed']
        assert r['returncode'] == 0 and f'{n} passed; 0 failed;'.encode() in raw
        observed = re.findall(rb'^test (\S+) \.\.\. ok$', raw, flags=re.M)
        assert len(observed) == n and [t.decode() for t in observed] == r['passed_tests']; tests.extend(observed)
    assert len(tests) == 76 and len(set(tests)) == 62
    capacity = data('host/capacity-command.json'); raw = read('host/07-c4-capacity.stdout')
    assert capacity['returncode'] == 0 and capacity['expected_passed'] == 1 and b'1 passed; 0 failed;' in raw
    assert capacity['passed_tests'][0].encode() in tests
    assert b'C4 MM registry: 490800 bytes, anonymous journal: 34816 bytes' in raw
    measured = data('host/capacity.json')
    assert measured['host_test_executions_including_measurement'] == 77 and measured['unique_tests_including_measurement'] == 62
    inventory = data('inventory/inventory.json'); assert inventory['input_count'] == len(inventory['inputs']) == 32
    for r in inventory['inputs']:
        raw = read('inventory/' + r['file']); assert len(raw) == r['bytes'] and sha(raw) == r['sha256']
    formal = data('formal/scope.json'); raw = read('formal/mm.elf')
    assert len(raw) == formal['elf_bytes'] == 677792 and sha(raw) == formal['elf_sha256']
    assert formal['native_elf_shape_gate'] and formal['native_call_depth_bytes'] == 20656
    assert formal['native_root_stack_limit_bytes'] == 131072
    assert read('formal/native-mm-call-depth.out') == b'OK _start 20656\n'
    assert 'LIMIT\t131072\n' in read('formal/native-mm-call-depth.in').decode()
    native_commands = data('formal/commands.json'); assert len(native_commands) == 8 and all(r['returncode'] == 0 for r in native_commands)
    assert [r['name'] for r in native_commands][-1] == 'static-gates'
    strict = data('validation/strict-summary.json'); assert len(strict) == 2 and all(r['returncode'] == 0 for r in strict)
    assert not formal['full_formal_gate'] and not formal['signing'] and not formal['qemu']
if '--current' in sys.argv:
    pub = json.loads((E / 'publication.json').read_text())
    for path, r in pub['owned_documents'].items(): assert sha((ROOT / path).read_bytes()) == r['sha256'], path
    for path, nav in pub['navigation'].items():
        text = (ROOT / path).read_text()
        assert all(text.count(r['new']) == 1 for r in nav.get('replacements', [])), path
        assert all(text.count(r['text']) == 1 for r in nav['insertions']), path
print('Verified all archive hashes, 566 repository inputs, host 77/62 including capacity measurement, complete Native MM ELF/stack witnesses and two strict' + (' + current owned report/navigation' if '--current' in sys.argv else ''))
