#!/usr/bin/env python3
"""Read snapshots and publication only; no source, build or guest execution."""
import argparse, hashlib, json, pathlib, re, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[5]
def sha(raw): return hashlib.sha256(raw).hexdigest()
def obj(name): return json.loads((HERE / name).read_text())
parser = argparse.ArgumentParser(); parser.add_argument('--current', action='store_true'); args = parser.parse_args()
manifest = obj('manifest.json')
assert len(manifest['members']) == 6
for p, v in manifest['members'].items():
    raw = (HERE / p).read_bytes(); assert len(raw) == v['bytes'] and sha(raw) == v['sha256'], p
idx, pub, scope = [obj(p) for p in ('input-index.json', 'publication.json', 'scope.json')]
drift = []
with zipfile.ZipFile(HERE / 'inputs.zip') as inputs, zipfile.ZipFile(HERE / 'checks.zip') as checks:
    assert len(idx['inputs']) == 11 and sum(p.endswith('.rs') for p in idx['inputs']) == 5
    for p, v in idx['inputs'].items():
        raw = inputs.read(p); assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
        assert v['equal_head'] == (v['sha256'] == v['head_sha256'])
        if args.current and sha((ROOT / p).read_bytes()) != v['sha256']: drift.append(p)
    receipt = inputs.read('openspec/changes/legacy-boot-image-hpa-overlap/evidence.md').decode()
    assert 'block 2144 = InvalidArg (virtio I/O)' in receipt and '/disk/bin/cmp' in receipt
    assert 'verify-normal.sh' in receipt and '返回 0' in receipt
    assert 'B MM/IP/store/blk 均 boot' in receipt
    tasks = inputs.read('openspec/changes/legacy-boot-image-hpa-overlap/tasks.md').decode()
    assert tasks.count('- [x]') == 4 and tasks.count('- [ ]') == 1
    source = inputs.read('crates/sos-services/src/bin/service_blk.rs').decode()
    assert 'match drv.transfer(block_no, false)' in source
    assert 'Err(BlkError::DeviceError) | Err(BlkError::IoError)' in source
    assert ' = InvalidArg (virtio I/O)' in source
    driver = inputs.read('crates/virtio-blk/src/lib.rs').decode()
    assert 'return Err(BlkError::IoError)' in driver and 'VIRTIO_BLK_S_OK => Ok(())' in driver
    assert 'self.dma_gpa = self.dma_gpa.wrapping_add(GUEST_OFFSET)' in driver
    assert scope['root_cause_confirmed'] is False and scope['raw_b_guest_log_archived'] is False
    assert scope['tests'] == scope['builds'] == scope['new_guest_runs'] == scope['compiler_artifacts_created'] == 0
    commands = json.loads(checks.read('commands.json'))
    assert len(commands) == 2 and all(c['rc'] == 0 and '--strict' in c['argv'] and c['input_drift'] == [] for c in commands)
    assert len(pub['supplemental_publication_inputs']) == 2
    for p, v in pub['supplemental_publication_inputs'].items():
        raw = inputs.read('publication-only/' + p); assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
    assert len(pub['owned_documents']) == 5
    for p, v in pub['owned_documents'].items():
        raw = checks.read('owned-documents/' + p); assert len(raw) == v['bytes'] and sha(raw) == v['sha256']
        if args.current:
            assert sha((ROOT / p).read_bytes()) == v['sha256']
            for link in re.findall(r'\]\(([^)]+)\)', raw.decode()):
                if not link.startswith(('http:', 'https:', '#')): assert (ROOT / p).parent.joinpath(link.split('#')[0]).exists(), link
    new_tasks = checks.read('owned-documents/openspec/changes/legacy-secondary-workspace-block-regression/tasks.md').decode()
    assert new_tasks.count('- [ ]') == 4 and new_tasks.count('- [x]') == 0
    report = checks.read('owned-documents/openspec/changes/poc-to-target-cutover/reviews/20261004-secondary-workspace-block.md').decode()
    assert len(re.findall(r'^\| SB\d\d \|', report, re.M)) == 8
    assert len(pub['navigation']) == 2
    if args.current:
        for p, v in pub['navigation'].items():
            text = (ROOT / p).read_text(); assert sha(text.encode()) == v['working_after_sha256']
            for a in reversed(v['insertions']):
                assert text.count(a['text']) == 1; text = text.replace(a['text'], '', 1)
            for r in reversed(v['replacements']):
                assert text.count(r['new']) == 1; text = text.replace(r['new'], r['old'], 1)
            assert sha(text.encode()) == v['working_before_sha256']
assert not drift, drift
print(json.dumps({'verified': True, 'clauses': 8, 'post_read_frozen_inputs': 11, 'strict': 2,
                  'unchecked_tasks': 4, 'root_cause_confirmed': False, 'new_guest_runs': 0,
                  'limits': 'static branch and committed receipt only; no source/artifact or guest executed'}))
