import hashlib,json,pathlib,sys,tarfile
E=pathlib.Path(__file__).resolve().parent
ROOT=pathlib.Path(__file__).resolve().parents[6]
manifest=json.loads((E/'manifest.json').read_text())
blob=(E/'bundle.tar.gz').read_bytes()
assert len(blob)==manifest['archive']['bytes']
assert hashlib.sha256(blob).hexdigest()==manifest['archive']['sha256']
with tarfile.open(E/'bundle.tar.gz','r:gz') as archive:
    records={r['name']:r for r in manifest['members']}
    assert len(records)==len(manifest['members'])
    names=archive.getnames()
    assert len(names)==len(set(names)) and set(names)==set(records)
    for name in names:
        assert not name.startswith('/') and '..' not in pathlib.PurePosixPath(name).parts
        data=archive.extractfile(name).read();r=records[name]
        assert len(data)==r['bytes'] and hashlib.sha256(data).hexdigest()==r['sha256'],name
    tests=json.load(archive.extractfile('observations/tests.json'))
    assert tests['unique_tests']==tests['executions']==8
    for r in tests['tests']:
        assert r['returncode']==0 and r['passed']==1
        assert b'1 passed; 0 failed;' in archive.extractfile('observations/'+r['stdout']).read()
    assert json.load(archive.extractfile('observations/compile-01-missing-machine-input.json'))['returncode']==101
    assert json.load(archive.extractfile('observations/compile.json'))['returncode']==0
    for name in names:
        if name.startswith('observations/strict-') and name.endswith('.json'):
            assert json.load(archive.extractfile(name))['returncode']==0
if '--current' in sys.argv:
    pub=json.loads((E/'publication.json').read_text())
    for name,r in pub['owned_documents'].items():
        assert hashlib.sha256((ROOT/name).read_bytes()).hexdigest()==r['sha256'],name
    for name,r in pub['navigation'].items():
        text=(ROOT/name).read_text()
        assert all(text.count(i['text'])==1 for i in r['insertions']),name
print('Verified archive hashes, exact 8 host observations, compile failures/success and strict receipts'+(' + current owned report/navigation' if '--current' in sys.argv else ''))
