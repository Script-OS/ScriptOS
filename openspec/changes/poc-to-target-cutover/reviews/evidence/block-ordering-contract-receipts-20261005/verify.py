"""Verify frozen audit bytes and recorded scope; never rerun implementation tests."""
import argparse, hashlib, json, pathlib, re, subprocess, zipfile

E = pathlib.Path(__file__).resolve().parent
ROOT = E.parents[5]
def sha(data): return hashlib.sha256(data).hexdigest()
def read_json(name): return json.loads((E / name).read_text())
parser = argparse.ArgumentParser()
parser.add_argument('--current', action='store_true', help='also verify owned report/navigation bytes')
args = parser.parse_args()
manifest = read_json('manifest.json')
data = (E / manifest['bundle']['path']).read_bytes()
assert len(data) == manifest['bundle']['bytes'] and sha(data) == manifest['bundle']['sha256']
with zipfile.ZipFile(E / 'bundle.zip') as z:
    assert len(z.namelist()) == len(set(z.namelist())) == manifest['member_count']
    assert set(z.namelist()) == set(manifest['members'])
    for name, record in manifest['members'].items():
        assert not name.startswith('/') and '..' not in pathlib.PurePosixPath(name).parts
        value = z.read(name)
        assert len(value) == record['bytes'] and sha(value) == record['sha256'], name
    strict = json.loads(z.read('checks/strict-results.json'))
    assert len(strict) == 6 and all(x['rc'] == 0 for x in strict)
    docs = json.loads(z.read('document-receipts/inventory.json'))
    assert sorted(c['tasks']['checked'] for c in docs['commits']) == [3, 3, 4, 6]
    assert all(c['tasks']['unchecked'] == 0 for c in docs['commits'])
    for prefix, inventory_name in [('document-source-facts', 'inventory.json'),
                                   ('uart-marker-inventory', 'inventory.json'),
                                   ('block-adapter-ordering', 'freeze.json')]:
        inv = json.loads(z.read(prefix + '/' + inventory_name))
        entries = inv['inputs'].items() if isinstance(inv['inputs'], dict) else ((r['path'], r) for r in inv['inputs'])
        for path, record in entries:
            frozen = z.read(prefix + '/inputs/' + path)
            n = record['bytes'] if 'bytes' in record else record['before_bytes']
            h = record['sha256'] if 'sha256' in record else record['before_sha256']
            assert len(frozen) == n and sha(frozen) == h, path
    block = z.read('block-adapter-ordering/inputs/crates/system-services/src/bin/block-driver.rs')
    assert all(s in block for s in [b'"fence io,i"', b'"fence i,rw"', b'"fence iorw,o"'])
    tasks = z.read('block-adapter-ordering/inputs/openspec/changes/block-dma-mmio-ordering-integrity/tasks.md').decode()
    assert tasks.count('- [ ]') == 5 and '- [x]' not in tasks
    committed = json.loads(z.read('block-committed-receipt/inventory.json'))
    assert committed['tasks_checked'] == 5 and committed['tasks_unchecked'] == 0
    source_path = 'crates/system-services/src/bin/block-driver.rs'
    assert z.read('block-committed-receipt/inputs/' + source_path) == block
    receipt_tasks = z.read('block-committed-receipt/inputs/openspec/changes/block-dma-mmio-ordering-integrity/tasks.md').decode()
    assert receipt_tasks.count('- [x]') == 5 and '- [ ]' not in receipt_tasks
pub = read_json('publication.json')
if args.current:
    for path, record in pub['owned_documents'].items():
        value = (ROOT / path).read_bytes()
        assert sha(value) == record['sha256'] and len(value) == record['bytes'], path
    for path, nav in pub['navigation'].items():
        text = (ROOT / path).read_text()
        assert all(text.count(r['new']) == 1 for r in nav.get('replacements', [])), path
        assert all(text.count(i['text']) == 1 for i in nav['insertions']), path
print(json.dumps({'ok': True, 'member_count': manifest['member_count'], 'strict_receipts': 6,
                  'accepted_doc_tasks': 16, 'ordering_snapshot_unchecked': 5, 'ordering_receipt_checked': 5,
                  'owned_current_checked': args.current, 'tests_reexecuted': False}, ensure_ascii=False))
