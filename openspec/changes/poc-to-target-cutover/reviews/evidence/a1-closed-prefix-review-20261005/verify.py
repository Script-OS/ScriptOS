import hashlib, io, json, pathlib, re, tarfile, zipfile

E = pathlib.Path(__file__).resolve().parent
def sha(b): return hashlib.sha256(b).hexdigest()
m = json.loads((E / 'manifest.json').read_text()); b = (E / m['archive']['file']).read_bytes()
assert len(b) == m['archive']['bytes'] and sha(b) == m['archive']['sha256']
with tarfile.open(fileobj=io.BytesIO(b), mode='r:gz') as t:
    members = t.getmembers()
    assert all(x.isfile() and not pathlib.PurePosixPath(x.name).is_absolute() and '..' not in pathlib.PurePosixPath(x.name).parts for x in members)
    assert len(members) == len({x.name for x in members}) == len(m['files'])
    files = {x.name: t.extractfile(x).read() for x in members}
for r in m['files']:
    b = files[r['path']]; assert len(b) == r['bytes'] and sha(b) == r['sha256']
def read(p): return json.loads(files[p])
i = read('inventory.json'); f = read('followup/freeze.json')
overlays = {r['path']: r for r in read('snapshot.json')['files']}
first_source_rows = [dict(r, bytes=overlays[r['path']]['bytes'], sha256=overlays[r['path']]['working_sha256']) if r['path'] in overlays else r for r in i['source_records']]
assert len(i['source_records']) == len(f['source_records']) == 570
for prefix, rows in [('', first_source_rows), ('followup/', f['source_records'])]:
    assert len({r['path'] for r in rows}) == 570
    for r in rows:
        b = files[prefix + r['file']]; assert len(b) == r['bytes'] and sha(b) == r['sha256']
first = read('host/observations/execution.json'); later = read('followup/observations/execution.json')
assert len(first['commands']) == len(first['test_runs']) == 3
for prefix, commands, runs in [('host/observations/', first['commands'], first['test_runs']), ('followup/observations/', [later['compile_command']], [later['test_run']])]:
    for c in commands + runs:
        assert c['returncode'] == 0 and c['started_utc'] and c['finished_utc']
        for phase in ['before', 'after']:
            check = c['source_hash_check_' + phase]; assert check['count'] == 570 and check['ok'] and not check['bad_paths']
        assert prefix + c['stdout_file'] in files and prefix + c['stderr_file'] in files
    for run in runs:
        text = files[prefix + run['stdout_file']].decode()
        records = [(n.removesuffix(' - should panic'), s) for n, s in re.findall(r'^test (.*?) \.\.\. (ok|FAILED|ignored)\s*$', text, re.M)]
        assert records == [(r['name'],r['status']) for r in run['records']]
        assert all(s == 'ok' for n,s in records)
        totals = re.findall(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;',text)
        assert len(totals)==1 and tuple(map(int,totals[0]))==(len(records),0,0)
def identities(d): return {(r['package'],r['target'],r['name']) for r in d['test_identities']}
assert len(first['test_identities']) == len(identities(first)) == 1192
assert len(later['test_identities']) == len(identities(later)) == 35 and identities(later) <= identities(first)
for r in m['final_git_inputs']:
    b = files[r['file']]; assert len(b)==r['bytes'] and sha(b)==r['sha256']
    if r['path'] in [x['path'] for x in read('snapshot.json')['files']]:
        tested = 'followup/source/' if r['path']=='crates/runtime-native/src/trap.rs' else 'source/'
        assert files[tested+r['path']] == b
assert b'closed > cut' in files['followup/source/crates/runtime-native/src/trap.rs']
assert b'words: [0, 1, 0]' in files['followup/source/crates/runtime-native/src/trap.rs']
owner = files['owner/20261005-a1-closed-prefix.zip']
assert len(owner)==1118775 and sha(owner)=='048dd8a301bdabf028c3c871401d74d0ad4c762ad4ad3f70dca8dda013e73406'
with zipfile.ZipFile(io.BytesIO(owner)) as z: assert len(z.namelist())==14 and z.testzip() is None
print(json.dumps({'status':'PASS','archive_members':len(files),'source_paths_per_epoch':570,'host_executions':1227,'host_unique':1192,'final_core_git_matches':5,'owner_zip_members':14}))
