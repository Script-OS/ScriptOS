#!/usr/bin/env python3
"""Read archived bytes only; optional current publication/source checks; no test/build/guest rerun."""
import argparse, hashlib, json, pathlib, re, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[5]
def sha(raw): return hashlib.sha256(raw).hexdigest()
def obj(name): return json.loads((HERE / name).read_text())
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true'); args = parser.parse_args()
manifest, idx, pub, scope = [obj(p) for p in ('manifest.json', 'index.json', 'publication.json', 'scope.json')]
for name, record in manifest['members'].items():
    raw = (HERE / name).read_bytes(); assert len(raw) == record['bytes'] and sha(raw) == record['sha256'], name
assert scope['actual_guest_runs'] == 5 and scope['fresh_valid_observations'] == 4
assert scope['excluded_log_freshness_runs'] == ['control-lifecycle']
assert not scope['root_cause_of_original_b2144_confirmed'] and not scope['production_modified']
assert scope['host_tests_run'] == 0 and not scope['peer_receipts_rerun']
assert not scope['formal_user_app_deps_acceptance'] and scope['original_tasks_checked'] == 0
with zipfile.ZipFile(HERE / 'sources.zip') as source, zipfile.ZipFile(HERE / 'products.zip') as product, zipfile.ZipFile(HERE / 'observations.zip') as obs:
    for z, key in [(source, 'sources'), (product, 'products'), (obs, 'observations')]:
        assert z.testzip() is None and sorted(z.namelist()) == sorted(idx[key])
        for name, record in idx[key].items():
            raw = z.read(name); assert len(raw) == record['bytes'] and sha(raw) == record['sha256'], name
    original = json.loads(obs.read('audit/source-index.json'))
    assert len(original['inputs']) == 626
    for rel, record in original['inputs'].items():
        assert idx['sources']['baseline/' + rel] == record
    artifacts = json.loads(obs.read('audit/artifacts.json'))
    assert artifacts['source_unchanged'] and len(artifacts['artifacts']) == 55
    for rel, record in artifacts['artifacts'].items(): assert idx['products']['baseline/' + rel] == record
    builds = json.loads(obs.read('audit/build-commands.json'))
    assert len(builds) == 7 and all(b['rc'] == 0 for b in builds)
    assert sum('build' in b['argv'] for b in builds) == 5
    assert json.loads(obs.read('audit/diagnostic-build.json'))['rc'] != 0
    assert b'E0425' in obs.read('audit/diagnostic-build.stderr')
    assert json.loads(obs.read('audit/diagnostic-build-02.json'))['rc'] == 0
    diagnostic = json.loads(obs.read('audit/diagnostic-product.json'))
    assert idx['products']['diagnostic/service-blk'] == {k: diagnostic[k] for k in ('bytes', 'sha256')}
    names = ['baseline', 'control-lifecycle', 'lifecycle-fresh', 'diagnostic-lifecycle', 'diagnostic-fresh']
    for name in names:
        record = json.loads(obs.read(name + '/observation.json'))
        assert record['runner_actual_returncode'] == 143 and record['runner_status_before_cleanup'] is None
        assert record['source_baseline'] == original['baseline_commit']
        for filename, expected in record['captured_files'].items():
            actual = idx['products']['disk-common.img'] if filename == 'disk.img' else idx['observations'][name + '/' + filename]
            assert actual == expected, (name, filename)
    baseline = obs.read('baseline/boot.log')
    assert baseline.count(b'FS /bin populated: 35 commands') == 2 and b'[B]sos:/>' in baseline
    lifecycle = obs.read('lifecycle-fresh/boot.log')
    sequence = [b'[B]sos:/> cmp /bin/cmp /disk/bin/cmp', b'cmp /bin/cmp /disk/bin/cmp -> identical',
                b'[B]sos:/> run hello', b'HELLO from package launch', b'ws: foreground switched to ws id 0',
                b'[A]sos:/> cmp /bin/cmp /disk/bin/cmp', b'block 2143 = InvalidArg (virtio I/O)',
                b'cmp /bin/cmp /disk/bin/cmp -> Store']
    cursor = 0
    for marker in sequence:
        cursor = lifecycle.index(marker, cursor) + len(marker)
    for name, sector in [('diagnostic-lifecycle', 2048), ('diagnostic-fresh', 2528)]:
        log = obs.read(name + '/boot.log').decode()
        assert f'block {sector} = InvalidArg (virtio I/O)' in log and '[A]sos:/>' not in log
        line = next(line for line in log.splitlines() if '[audit-blk] failed ' in line)
        fields = {int(k): int(v, 16) for k, v in re.findall(r'(\d+)=(0x[0-9a-f]+)', line)}
        assert fields[0] == sector and fields[1] == 0x85810000
        assert fields[5] == fields[17] == 1
        assert fields[8] == fields[20] == 1 and fields[9] == fields[21] == 0
        assert fields[11] == fields[23] == 0xff and fields[12] == fields[24] == 0
        assert fields[6] == 0x85810000 and fields[18] == 0x87810000
        assert fields[7] == 0x85810 and fields[19] == 0x87810
    assert json.loads(obs.read('diagnostic-lifecycle/observation.json'))['observation_end_reason'] == 'observation_deadline'
    assert json.loads(obs.read('diagnostic-fresh/observation.json'))['events'][0].get('stdin_utf8') is None
    strict = json.loads(obs.read('audit/strict-commands.json'))
    assert len(strict) == 2 and all(c['rc'] == 0 and '--strict' in c['argv'] for c in strict)
    mmio = source.read('external/qemu-v11.1.1/virtio-mmio.c').decode()
    assert 'if (value == 0) {\n            virtio_mmio_soft_reset(proxy);' in mmio
    core = source.read('external/qemu-v11.1.1/virtio.c').decode()
    assert 'vdev->status = 0;' in core
    for rel, record in pub['owned_documents'].items():
        raw = obs.read('publication/' + rel); assert len(raw) == record['bytes'] and sha(raw) == record['sha256']
        assert len(re.findall(r'^\| BL\d\d \|', raw.decode(), re.M)) == 12
        if args.current:
            assert sha((ROOT / rel).read_bytes()) == record['sha256']
            for link in re.findall(r'\]\(([^)]+)\)', raw.decode()):
                if not link.startswith(('http:', 'https:', '#')): assert (ROOT / rel).parent.joinpath(link.split('#')[0]).exists(), link
    if args.current:
        for rel in ['crates/virtio-blk/src/lib.rs', 'crates/sos-services/src/bin/service_blk.rs', 'crates/sos-services/src/bin/service_mm.rs']:
            assert sha((ROOT / rel).read_bytes()) == idx['sources']['baseline/' + rel]['sha256'], rel
        for rel, record in pub['navigation'].items():
            text = (ROOT / rel).read_text()
            assert all(text.count(i['text']) == 1 for i in record['insertions'])
            assert all(text.count(r['new']) == 1 for r in record['replacements'])
print(json.dumps({'verified': True, 'clauses': 12, 'guest_runs': 5, 'excluded_runs': 1,
                  'complete_normal_passes': 0, 'original_b2144_root_cause_confirmed': False,
                  'limits': 'Archived byte/record cross-check; no test, build or guest rerun.'}))
