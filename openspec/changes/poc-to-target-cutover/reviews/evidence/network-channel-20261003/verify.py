"""Read-only evidence reconciliation. Does not run tests or mutate files."""
import hashlib,json,pathlib,re,subprocess,sys,zipfile

HERE=pathlib.Path(__file__).resolve().parent
ROOT=HERE.parents[5]
assert (ROOT/'Cargo.toml').is_file()
sha=lambda data:hashlib.sha256(data).hexdigest()
read=lambda name:json.loads((HERE/name).read_text())
manifest=read('manifest.json')
for name,expected in manifest['members'].items():
    assert sha((HERE/name).read_bytes())==expected,name
report=ROOT/manifest['report']['path']
assert sha(report.read_bytes())==manifest['report']['sha256']
assert re.findall(r'^\| (N\d\d) \|',report.read_text(),re.M)==['N%02d'%i for i in range(1,27)]
baseline=read('baseline.json')
immutable={p:h for p,h in baseline['inputs'].items() if p.startswith('crates/') or p in ['Cargo.toml','Cargo.lock']}
assert len(immutable)==19
original={}
for path,expected in immutable.items():
    raw=subprocess.check_output(['git','show',baseline['head']+':'+path],cwd=ROOT)
    assert sha(raw)==expected,path
    original[path]=raw
for item in read('source-slices.json'):
    raw=original[item['path']]
    assert sha(raw)==item['file_sha256']
    lines=raw.decode().splitlines(keepends=True)
    assert ''.join(lines[item['first']-1:item['last']])==item['text']
with zipfile.ZipFile(HERE/'raw-execution.zip') as archive:
    members=read('raw-execution-members.json')
    assert len(members)==48 and len(archive.namelist())==48
    assert set(archive.namelist())=={m['path'] for m in members}
    for m in members:
        raw=archive.read(m['path']);assert sha(raw)==m['sha256'] and len(raw)==m['bytes']
    raw_tests=archive.read('checks-pinned/test.stdout').decode()
    actual=re.findall(r'^test (\S+) \.\.\. ok$',raw_tests,re.M)
    execution=read('execution-summary.json')
    assert len(actual)==len(set(actual))==17
    assert set(actual)==set(execution['passed_test_names'])
    assert all(r['return_code']==0 for r in execution['records'])
    pinned=json.loads(archive.read('checks-pinned/manifest.json'))
    assert pinned==execution
    assert pinned['records'][0]['env_overrides']['RUSTC'].endswith('/stable-aarch64-apple-darwin/bin/rustc')
    first=json.loads(archive.read('first-link-attempt/execution.json'))
    assert first['runs'][-1]['label']=='link' and first['runs'][-1]['rc']==1
    assert 'E0514' in archive.read('first-link-attempt/link.stderr').decode()
    assert first['source_sha256']==sha(archive.read('primitive-first-observation/observer.rs'))
    observations=[json.loads(line) for line in archive.read('final-observation/observe.stdout').decode().splitlines()]
    assert observations==read('observations.json') and len(observations)==14
    observation=read('observation-execution.json')
    assert all(r['rc']==0 for r in observation['runs'])
    assert observation['source_sha256']==sha((HERE/'observer.rs').read_bytes())
    assert observation['rlib_sha256']==pinned['rlibs'][0]['sha256']
declared=[]
for path,tests in read('inventory.json')['tests']['declarations'].items():
    if not tests:continue
    lines=original[path].decode().splitlines()
    mod=pathlib.Path(path).stem
    for test in tests:
        line=test['line']
        assert lines[line-1].strip()=='#[test]'
        assert 'fn '+test['name']+'(' in lines[line]
        declared.append(mod+'::tests::'+test['name'])
assert set(declared)==set(actual) and len(declared)==17
o={x['case']:x for x in observations}
assert o['rx_valid_control']['result']=='Ok(Some(2))'
assert o['rx_small_caller_buffer']['rx_frames_after']==0
assert o['rx_id_narrowing']['result']=='Ok(Some(2))'
assert o['rx_id_out_of_range']['result']=='panic' and o['rx_id_out_of_range']['rx_frames_after']==1
assert o['rx_length_crosses_descriptor']['last']==183
assert o['tx_late_ack']['first']=='Err(DeviceError)' and o['tx_late_ack']['second']=='Ok(())'
assert o['tx_wrong_completion']['result']=='Ok(())'
assert o['tx_reuse_after_timeouts']['first_buffer_now']==128
assert o['rx_notification']['notify_before']==o['rx_notification']['notify_after_recv_and_poll']
assert o['latency_rx_slot_0']['latency_ticks']==100 and o['latency_rx_slot_3']['latency_ticks']==200
assert o['dma_initialization_sequence']['kind']=='source_derived_reduced_sequence'
assert sum(x['kind'].startswith('unchanged_net_rlib') for x in observations)==13
validation=read('validation/results.json')
assert len(validation['commands'])==6 and all(r['rc']==0 for r in validation['commands'])
for path,expected in manifest['proposal_files'].items():
    assert sha((ROOT/path).read_bytes())==expected,path
if '--current' in sys.argv:
    for p,h in immutable.items():assert sha((ROOT/p).read_bytes())==h,p
    for item in read('cleanup.json'):assert not (ROOT/item['path']).exists()
    publication=read('publication.json')
    for path,expected in baseline['foreign_tracked'].items():
        raw=(ROOT/path).read_bytes()
        for op in publication['operations']:
            if op['path']==path:
                block=op['block'].encode();assert raw.count(block)==1
                raw=raw.replace(block,b'',1)
        assert sha(raw)==expected,path
    for change in manifest['changes']:
        tasks=(ROOT/'openspec/changes'/change/'tasks.md').read_text()
        assert len(re.findall(r'^- \[ \]',tasks,re.M))==5 and '- [x]' not in tasks
        assert 'PROPOSED' in (ROOT/'openspec/changes'/change/'proposal.md').read_text()
print(json.dumps({'clauses':26,'immutable_inputs':len(immutable),'actual_unique_tests':len(actual),'final_observations':len(observations),'rlib_observations':13,'source_derived_sequences':1,'source_slices':len(read('source-slices.json')),'raw_members':len(members),'strict_commands':6,'changes':len(manifest['changes'])}))
