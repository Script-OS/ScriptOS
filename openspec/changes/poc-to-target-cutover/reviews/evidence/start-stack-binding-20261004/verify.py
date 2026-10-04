#!/usr/bin/env python3
"""Read-only archived evidence validation; never builds or runs guest code."""
import hashlib,json,pathlib,re,sys,zipfile
E=pathlib.Path(__file__).resolve().parent
ROOT=E.parents[5]
def sha(b):return hashlib.sha256(b).hexdigest()
m=json.loads((E/'manifest.json').read_text())
for name,r in m['files'].items():
    b=(E/name).read_bytes();assert len(b)==r['bytes'] and sha(b)==r['sha256'],name
with zipfile.ZipFile(E/'checks.zip') as checks,zipfile.ZipFile(E/'inputs.zip') as inputs,zipfile.ZipFile(E/'supplement-inputs.zip') as supplement,zipfile.ZipFile(E/'artifacts.zip') as artifacts:
    j=lambda n:json.loads(checks.read(n))
    index=j('input-index.json');si=j('supplement-index.json');commands=j('commands.json');census=j('test-census.json');scope=j('scope.json');formal=j('formal-artifact.json')
    assert len(index['inputs'])==331 and sum(r['source_or_build_input'] for r in index['inputs'])==320
    assert len(index['reachable_path_crate_manifests'])==12 and len(si['inputs'])==3
    for z,rows in [(inputs,index['inputs']),(supplement,si['inputs'])]:
        assert sorted(z.namelist())==sorted(r['path'] for r in rows)
        for r in rows:
            b=z.read(r['path']);assert sha(b)==r['sha256'] and len(b)==r['bytes'],r['path']
    dirty=[r['path'] for r in index['inputs'] if r['source_or_build_input'] and not r['equals_head']]
    assert dirty==['crates/sos-kernel/src/lifecycle.rs']
    assert len(commands)==13 and all(r['rc']==0 and not r['before_drift'] and not r['after_drift'] for r in commands)
    assert all(r['utc_end']<=si['utc'] for r in commands[:10])
    assert all(r['utc_start']>=si['utc'] for r in commands[10:])
    actual=[]
    for stem,key,count in [('05-stack-pager-control-tests','selected_tests',16),('06-boot-generation-tests','boot_generation_tests',104),('10-publication-boot-controls','additional_controls',3)]:
        stdout=checks.read(stem+'.stdout').decode()
        names=re.findall(r'^test (\S+) \.\.\. ok$',stdout,re.M)
        match=re.search(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;',stdout)
        assert names==census[key] and len(names)==count and match and tuple(map(int,match.groups()))==(count,0,0),stem
        actual+=names
    assert len(actual)==len(set(actual))==census['unique_original_tests']==scope['unique_tests']==123
    for module in ['lifecycle','boot_generation']:
        source=inputs.read('crates/sos-kernel/src/'+module+'.rs').decode()
        declared=set(re.findall(r'#\[test\]\s*fn\s+(\w+)\s*\(',source))
        for name in actual:
            if name.startswith(module+'::tests::'):assert name.rsplit('::',1)[1] in declared,name
    strict=[r for r in commands if '-strict-' in r['name']]
    assert len(strict)==2 and all('--strict' in r['argv'] for r in strict)
    assert '-Z' in commands[11]['argv'] and 'formal-c3,c4-memory-import' in commands[11]['argv']
    assert formal['archived'] and sha(artifacts.read(formal['archive_member']))==formal['sha256']
    elf=artifacts.read(formal['archive_member']);assert elf[:4]==b'\x7fELF' and int.from_bytes(elf[16:18],'little')==3 and int.from_bytes(elf[18:20],'little')==243
    assert not j('test-binary.json')['archived']
    inv=j('luna-inventory.json');control=j('luna-control-inventory.json');lookup={r['path']:r for r in index['inputs']}
    for capture in [inv['capture']['inputs_after'],control['capture']['sources_after']]:
        for path,r in capture.items():assert lookup[path]['sha256']==r['sha256'],path
    assert scope['scope_count']==19 and scope['new_findings']==0 and scope['original_unchecked_tasks']==5
    tasks=inputs.read('openspec/changes/start-stack-binding-integrity/tasks.md').decode()
    assert len(re.findall(r'^- \[ \]',tasks,re.M))==5 and '- [x]' not in tasks
    assert scope['qemu_runs']==scope['signing_runs']==0 and not scope['product_source_edits_by_this_audit']
pub=json.loads((E/'publication.json').read_text())
for path,r in pub['owned_documents'].items():assert sha((ROOT/path).read_bytes())==r['sha256'],path
report=next(iter(pub['owned_documents']));text=(ROOT/report).read_text()
assert re.findall(r'^\| (SB\d\d) \|',text,re.M)==['SB%02d'%i for i in range(1,20)]
for href in re.findall(r'\[[^\]]*\]\(([^)]+)\)',text):
    if '://' not in href and not href.startswith('#'):
        assert ((ROOT/report).parent/href.split('#',1)[0]).resolve().exists(),href
cleanup=json.loads((E/'cleanup.json').read_text())
assert cleanup['absent_after'] and cleanup['archived_and_verified_before_cleanup'] and not cleanup['other_targets_deleted']
result={'archive_valid':True,'review_items':19,'unique_original_tests':123,'commands':13,'strict_passes':2,'formal_kernel_elf_archived':True,'qemu_runs':0,'owned_cache_bytes_deleted':cleanup['bytes_before_delete']}
if '--current' in sys.argv:
    drift=[]
    for r in index['inputs']+si['inputs']:
        p=ROOT/r['path'];current=sha(p.read_bytes()) if p.is_file() else None
        if current!=r['sha256']:drift.append({'path':r['path'],'frozen':r['sha256'],'current':current})
    result['current_input_drift']=drift
    result['current_drift_does_not_invalidate_frozen_run']=True
print(json.dumps(result,ensure_ascii=False,indent=2))
