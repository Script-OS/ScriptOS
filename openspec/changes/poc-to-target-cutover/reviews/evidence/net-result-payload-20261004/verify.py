#!/usr/bin/env python3
"""Byte-only review verifier; never execute or import archived source/artifacts."""
import argparse, hashlib, json, pathlib, re, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[5]
def sha(raw): return hashlib.sha256(raw).hexdigest()
def json_file(name): return json.loads((HERE / name).read_text())
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true'); args = parser.parse_args()
manifest = json_file('manifest.json')
assert len(manifest['members']) == 6
for p, v in manifest['members'].items():
    raw = (HERE / p).read_bytes(); assert len(raw) == v['bytes'] and sha(raw) == v['sha256'], p
idx, scope, pub = [json_file(p) for p in ('input-index.json', 'scope.json', 'publication.json')]
core_drift, contract_drift = [], []
with zipfile.ZipFile(HERE / 'inputs.zip') as inputs, zipfile.ZipFile(HERE / 'checks.zip') as checks:
    records = {v['path']: v for v in idx['repository_inputs']}
    assert len(records) == 20 and sum(v['equals_HEAD'] for v in records.values()) == 12
    assert sum(p.endswith('.rs') for p in records) == 4
    assert idx['head_stable'] and idx['head_start'] == idx['head_end'] == scope['baseline_head']
    for p, v in records.items():
        raw = inputs.read(p)
        assert len(raw) == v['bytes'] == v['snapshot_bytes']
        assert sha(raw) == v['sha256'] == v['snapshot_sha256'] == v['sha_after']
        assert v['unchanged_during_capture'] and v['equals_HEAD'] == (v['sha256'] == v['head_sha256'])
        if args.current and sha((ROOT / p).read_bytes()) != v['sha256']:
            (core_drift if p.endswith('.rs') else contract_drift).append(p)
    log = inputs.read('external/peer-verify.log'); log_record = idx['external_log']
    assert len(log) == log_record['bytes'] == 687728 and sha(log) == log_record['sha256'] == log_record['sha_after']
    lines = log.decode().split('\n')
    assert lines[7304] == log_record['round_complete_line_7305']
    assert lines[7305] == log_record['panic_line_7306']
    assert '8 frames x 1024B byte-exact, rx_bytes 8192' in lines[7304] and 'echo_samples 8' in lines[7304]
    assert 'net_test.rs:171' in lines[7305] and 'PANIC' in lines[7305]
    assert all(v['sha_equal_current'] is None for v in idx['isolated_copy_comparison']['files'])
    assert scope['external_peer_log_outer_rc_known'] is False and scope['external_build_source_comparison_available'] is False
    assert len(pub['supplemental_publication_inputs']) == 3
    for p, v in pub['supplemental_publication_inputs'].items():
        raw = inputs.read('publication-only/' + p)
        assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
    excerpts = json.loads(checks.read('excerpts.json'))
    assert len(excerpts['records']) == 10 and sum(v['compiled'] for v in excerpts['records']) == 7
    fixture = checks.read('fixture.rs')
    assert sha(fixture) == excerpts['fixture_sha256']
    pieces = {}
    for v in excerpts['records']:
        source = inputs.read(v['source']); assert sha(source) == v['source_sha256']
        raw = b''.join(source.splitlines(keepends=True)[v['start_line'] - 1:v['end_line']])
        assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
        assert checks.read(v['name'] + '.rs') == raw
        pieces[v['name']] = raw
        assert (raw in fixture) == v['compiled']
    expected = b''.join(pieces[n] for n in ['message-struct', 'message-impl', 'message-layout', 'result-magic', 'frame-len', 'round-frames'])
    expected += b'\nfn current_encode(result: &mut Message, round_ok: u32, rx_bytes: u64, throughput: u64, rx_frames: u32, samples: &Samples) {\n' + pieces['result-encoder'] + b'}\n'
    assert fixture == expected
    assert pieces['result-encoder'].count(b'copy_from_slice') == 7
    assert b'pub payload: [u8; 32]' in pieces['message-struct']
    assert b'payload_u64(&result, 32)' in pieces['pm-result-decoder']
    assert b'off + 4' in pieces['pm-payload-u64'] and b'read_volatile' in pieces['pm-payload-u32']
    commands = json.loads(checks.read('commands.json'))
    assert len(commands) == 5 and all(c['rc'] == 0 for c in commands)
    assert all(c['input_drift'] == [] for c in commands[:3])
    assert all('--strict' in c['argv'] and c['core_source_drift'] == [] for c in commands[3:])
    assert commands[0]['argv'] == ['rustc', '--version', '--verbose'] and '--test' in commands[1]['argv']
    stdout = checks.read('seven-observations.stdout').decode()
    assert '7 passed; 0 failed;' in stdout
    observations = json.loads(checks.read('observations.json'))
    parsed = [json.loads(line.split('OBS_JSON=', 1)[1]) for line in stdout.splitlines() if 'OBS_JSON=' in line]
    assert parsed == observations and len(observations) == 7
    assert {o['name'] for o in observations if o['panicked']} == {'current-nominal', 'current-failure', 'current-empty', 'current-large-ticks'}
    for o in observations:
        assert o['payload_bytes'] == 32
        if o['panicked']:
            assert o['kind'] == 'current-production-excerpt' and o['required_bytes'] == 40 and o['first_six_fields_written']
        else:
            assert o['kind'] == 'compact-feasibility-model' and o['required_bytes'] == 32 and o['exact_fields']
    assert checks.read('seven-observations.stderr').count(b'range end index 40 out of range for slice of length 32') == 4
    preflight = json.loads(checks.read('preflight-failure.json'))
    assert preflight == scope['preflight_failure'] and preflight['rc'] == 1 and preflight['compilation_or_observation_started'] is False
    assert preflight['drift'] == ['openspec/changes/legacy-boot-image-hpa-overlap/evidence.md']
    binary = checks.read('observer')
    assert len(binary) == scope['archived_binary']['bytes'] and sha(binary) == scope['archived_binary']['sha256']
    cleanup = json.loads(checks.read('cleanup.json'))
    assert cleanup['observer_removed_after_archive_readback'] and cleanup['bytes_removed'] == len(binary)
    assert cleanup['no_cargo_cache_created'] and cleanup['foreign_targets_untouched']
    assert len(pub['owned_documents']) == 5
    for p, v in pub['owned_documents'].items():
        raw = checks.read('owned-documents/' + p); assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
        if args.current:
            assert sha((ROOT / p).read_bytes()) == v['sha256']
            for link in re.findall(r'\]\(([^)]+)\)', raw.decode()):
                if not link.startswith(('http:', 'https:', '#')): assert (ROOT / p).parent.joinpath(link.split('#')[0]).exists(), link
    tasks = checks.read('owned-documents/openspec/changes/legacy-net-result-payload-integrity/tasks.md').decode()
    assert tasks.count('- [ ]') == 4 and tasks.count('- [x]') == 0
    report = checks.read('owned-documents/openspec/changes/poc-to-target-cutover/reviews/20261004-net-result-payload.md').decode()
    assert len(re.findall(r'^\| NR\d\d \|', report, re.M)) == 16
    assert len(pub['navigation']) == 2
    if args.current:
        for p, v in pub['navigation'].items():
            text = (ROOT / p).read_text(); assert sha(text.encode()) == v['working_after_sha256']
            for a in reversed(v['insertions']):
                assert text.count(a['text']) == 1; text = text.replace(a['text'], '', 1)
            assert sha(text.encode()) == v['working_before_sha256']
    assert scope['original_tests_rerun'] == scope['cargo_or_rv64_builds'] == scope['new_guest_runs'] == 0
assert not core_drift, core_drift
print(json.dumps({'verified': True, 'clauses': 16, 'inputs': 20, 'source_excerpts': 10,
                  'new_observations': 7, 'wrong_current_panics': 4, 'model_controls': 3, 'strict': 2,
                  'unchecked_tasks': 4, 'peer_log_reused': True, 'new_guest_runs': 0,
                  'historical_contract_drift': contract_drift, 'limits': 'frozen byte read only, no archived code/artifact executed'}))
