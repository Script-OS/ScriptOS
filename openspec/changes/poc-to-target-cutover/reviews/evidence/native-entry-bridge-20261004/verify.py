#!/usr/bin/env python3
"""Read frozen evidence bytes only; never import or execute archived code."""
import argparse, ast, hashlib, json, pathlib, re, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[5]
def sha(raw): return hashlib.sha256(raw).hexdigest()
def read_json(name): return json.loads((HERE / name).read_text())
parser = argparse.ArgumentParser()
parser.add_argument('--current', action='store_true')
args = parser.parse_args()
manifest = read_json('manifest.json')
assert len(manifest['members']) == 6
for name, item in manifest['members'].items():
    raw = (HERE / name).read_bytes()
    assert len(raw) == item['bytes'] and sha(raw) == item['sha256'], name
idx, scope, pub = [read_json(p) for p in ('input-index.json', 'scope.json', 'publication.json')]
drift = []
with zipfile.ZipFile(HERE / 'inputs.zip') as inputs, zipfile.ZipFile(HERE / 'checks.zip') as checks:
    frozen = idx['compiler_frozen_source']; source = inputs.read(frozen['path'])
    assert len(source) == frozen['bytes'] and sha(source) == frozen['sha256'] and frozen['frozen_before_metadata']
    later = idx['post_compile_inventory']
    assert len(later) == 31 and sum(v['equal_head'] for v in later.values()) == 28
    assert {p for p, v in later.items() if not v['equal_head']} == {
        'docs/decisions/index.md', 'openspec/changes/c5-native-application-launch/tasks.md',
        'openspec/changes/c5-native-application-launch/implementation-plan.md'}
    for p, v in later.items():
        raw = inputs.read(p)
        assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
        assert v['equal_head'] == (v['sha256'] == v['head_sha256'])
    if args.current:
        for p, v in {frozen['path']: frozen, **later}.items():
            if sha((ROOT / p).read_bytes()) != v['sha256']: drift.append(p)
    consumers = idx['macro_consumers']
    assert len(consumers) == 13
    for c in consumers:
        assert c['invocations'] == 1 and later[c['path']]['equal_head']
        assert len(re.findall(rb'scriptos_native_entry!\s*\(', inputs.read(c['path']))) == 1
    assert len(pub['supplemental_publication_inputs']) == 2
    for p, v in pub['supplemental_publication_inputs'].items():
        raw = inputs.read('publication-only/' + p)
        assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
    obs = json.loads(checks.read('observations.json'))
    macro = re.search(rb'^#\[macro_export\]\nmacro_rules! scriptos_native_entry \{\n.*?^}\n', source, re.M | re.S).group(0)
    assert macro == checks.read('entry-macro.rs') and sha(macro) == obs['macro_sha256']
    assert obs['source_sha256'] == frozen['sha256']
    unsafe_macro = macro.replace(b'        extern "C" fn __scriptos_native_rust_entry(', b'        unsafe extern "C" fn __scriptos_native_rust_entry(', 1)
    assert unsafe_macro != macro
    literals = {}
    for node in ast.parse(checks.read('probe.py').decode()).body:
        if isinstance(node, ast.Assign) and len(node.targets) == 1 and isinstance(node.targets[0], ast.Name):
            if node.targets[0].id in ('stub', 'safe_caller', 'unsafe_caller'):
                literals[node.targets[0].id] = ast.literal_eval(node.value).encode()
    assert set(literals) == {'stub', 'safe_caller', 'unsafe_caller'}
    cases = [('current-macro-safe-caller', macro, literals['safe_caller'], 0),
             ('local-unsafe-signature-rejects-safe-caller', unsafe_macro, literals['safe_caller'], 1),
             ('local-unsafe-signature-contract-caller', unsafe_macro, literals['unsafe_caller'], 0)]
    assert len(obs['commands']) == 3
    for c, (name, m, caller, rc) in zip(obs['commands'], cases):
        assert c['name'] == name and c['rc'] == c['expected_rc'] == rc and c['source_unchanged']
        assert c['source_sha256'] == frozen['sha256']
        assert '--emit=metadata' in c['argv'] and '--crate-type=lib' in c['argv']
        assert checks.read(name + '.rs') == literals['stub'] + m + caller
        assert checks.read(name + '.stdout') == b''
    stderr = checks.read(cases[1][0] + '.stderr')
    assert b'E0133' in stderr and b'E0308' in stderr
    commands = json.loads(checks.read('commands.json'))
    assert len(commands) == 6 and commands[1:4] == obs['commands']
    assert all(c['rc'] == c['expected_rc'] for c in commands)
    assert commands[0]['argv'] == ['rustc', '--version', '--verbose'] and commands[0]['rc'] == 0
    assert b'host: aarch64-apple-darwin' in checks.read('rustc-version.stdout')
    assert b'rustc 1.98.1' in checks.read('rustc-version.stdout')
    for c in commands[4:]:
        assert '--strict' in c['argv'] and c['rc'] == 0 and c['input_drift'] == []
    artifacts = scope['archived_metadata']
    assert len(artifacts) == 2 and sum(v['bytes'] for v in artifacts.values()) == 11473
    for p, v in artifacts.items():
        raw = checks.read(p)
        assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
    cleanup = json.loads(checks.read('cleanup.json'))
    assert cleanup['metadata_removed_after_archive_readback'] and cleanup['bytes_removed'] == 11473
    assert set(cleanup['files_removed']) == set(artifacts)
    assert cleanup['no_cargo_cache_created'] and cleanup['foreign_targets_untouched']
    assert len(pub['owned_documents']) == 5
    for p, v in pub['owned_documents'].items():
        raw = checks.read('owned-documents/' + p)
        assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
        if args.current:
            assert sha((ROOT / p).read_bytes()) == v['sha256']
            for link in re.findall(r'\]\(([^)]+)\)', raw.decode()):
                if not link.startswith(('http:', 'https:', '#')):
                    assert (ROOT / p).parent.joinpath(link.split('#')[0]).exists(), link
    tasks = checks.read('owned-documents/openspec/changes/native-entry-bridge-rust-safety-boundary/tasks.md').decode()
    assert tasks.count('- [ ]') == 4 and tasks.count('- [x]') == 0
    report = checks.read('owned-documents/openspec/changes/poc-to-target-cutover/reviews/20261004-native-entry-bridge.md').decode()
    assert len(re.findall(r'^\| NE\d\d \|', report, re.M)) == 20
    assert len(pub['navigation']) == 2
    if args.current:
        for p, v in pub['navigation'].items():
            text = (ROOT / p).read_text()
            if sha(text.encode()) != v['working_after_sha256']: drift.append(p)
            for item in reversed(v['insertions']):
                assert text.count(item['text']) == 1; text = text.replace(item['text'], '', 1)
            assert sha(text.encode()) == v['working_before_sha256']
    assert scope['metadata_return_codes'] == [0, 1, 0] and scope['total_commands'] == 6
    assert scope['unit_or_host_runtime_tests'] == scope['cargo_or_rv64_builds'] == scope['guest_runs'] == 0
assert not drift, drift
print(json.dumps({'verified': True, 'clauses': 20, 'compiler_frozen_sources': 1, 'later_inventory': 31,
                  'consumer_declarations': 13, 'metadata_return_codes': [0, 1, 0], 'strict': 2,
                  'unchecked_tasks': 4, 'own_metadata_cleaned_bytes': 11473,
                  'limits': 'byte verification only; no archived code, metadata artifact or guest executed'}))
