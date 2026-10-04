#!/usr/bin/env python3
"""Read-only publication and frozen evidence verification; never runs product tests."""
import hashlib,json,pathlib,re,shlex,struct,sys,zipfile
E=pathlib.Path(__file__).resolve().parent;ROOT=E.parents[5]
def sha(b):return hashlib.sha256(b).hexdigest()
def read_json(z,n):return json.loads(z.read(n))
manifest=json.loads((E/'manifest.json').read_text())
for n,r in manifest['files'].items():
 b=(E/n).read_bytes();assert len(b)==r['bytes'] and sha(b)==r['sha256'],n
with zipfile.ZipFile(E/'checks.zip') as c,zipfile.ZipFile(E/'inputs.zip') as z:
 idx=read_json(c,'input-index.json');rows=idx['inputs'];known={r['path']:r for r in rows}
 assert len(rows)==len(known)==318 and len(z.namelist())==len(set(z.namelist()))==318 and set(z.namelist())==set(known)
 assert sum(r['source_or_build_input'] for r in rows)==300 and len(idx['reachable_path_crate_manifests'])==10
 assert all(r['equals_head'] for r in rows if r['source_or_build_input'])
 for r in rows:
  b=z.read(r['path']);assert len(b)==r['bytes'] and sha(b)==r['sha256'],r['path']
 commands=read_json(c,'commands.json');assert len(commands)==11
 for r in commands:
  assert r['rc']==0 and not r['before_drift'] and not r['after_drift'] and r['head_before']==r['head_after']==idx['head'],r['name']
  for suffix in ['.stdout','.stderr']:assert r['name']+suffix in c.namelist()
 census=read_json(c,'test-census.json');names=census['selected_tests']
 assert len(names)==len(set(names))==census['unique_original_tests']==6 and census['executed']==names
 declarations=re.findall(r'^fn (\w+)\(',z.read('crates/packaging/tests/native_load.rs').decode(),re.M)
 for r,name in zip(commands[3:9],names):
  assert name in declarations and r['argv'][1:]==[name,'--exact','--test-threads=1']
  s=c.read(r['name']+'.stdout').decode();assert re.findall(r'^test (\S+) \.\.\. ok$',s,re.M)==[name]
  assert 'test result: ok. 1 passed; 0 failed;' in s
 for r,change in zip(commands[9:],['c5-native-application-launch','poc-to-target-cutover']):
  assert r['argv'][1:]==['validate',change,'--strict'] and change in c.read(r['name']+'.stdout').decode()
 assert '--no-run' in commands[2]['argv'] and '--locked' in commands[2]['argv'] and '--offline' in commands[2]['argv']
 compiler=[json.loads(s) for s in c.read(commands[2]['name']+'.stdout').decode().splitlines() if s.startswith('{')]
 ex=[{'name':r['target']['name'],'kind':r['target']['kind'],'path':r['executable']} for r in compiler if r.get('reason')=='compiler-artifact' and r.get('executable')]
 assert ex==read_json(c,'host-compiler-executables.json') and len(ex)==6 and sum(x['kind']==['test'] for x in ex)==1
 binary=read_json(c,'test-binary.json');assert binary['archived'] and binary['bytes']==1511776 and binary['sha256']=='3d8222ba1db10051daf2b5915f62bab449603af6747a7218109943ccd5d08a9b'
 assert all(r['argv'][0]==binary['path'] for r in commands[3:9])
 with zipfile.ZipFile(E/'test-artifacts.zip') as a:
  assert a.namelist()==[binary['archive_member']];b=a.read(binary['archive_member']);assert len(b)==binary['bytes'] and sha(b)==binary['sha256']
 deps=read_json(c,'compiled-local-inputs.json');assert deps['depfiles']==52 and len(deps['local_dependency_paths'])==137 and not deps['missing'] and set(deps['local_dependency_paths'])<=set(known)
 # Reconstruct local source names from original compiler depfiles. Ignore owned
 # generated/cache paths and registry paths; no cached index is used.
 reconstructed=set();cache=pathlib.Path(binary['path']).parents[3]
 with zipfile.ZipFile(E/'dependency-files.zip') as a:
  assert len(a.namelist())==len(set(a.namelist()))==52
  for n in a.namelist():
   for token in shlex.split(a.read(n).decode().replace('\\\n',' ')):
    q=pathlib.Path(token.rstrip(':'))
    if not q.is_absolute():q=ROOT/q
    q=q.resolve()
    if q.is_relative_to(ROOT) and not q.is_relative_to(cache):
     p=q.relative_to(ROOT).as_posix()
     if p in known or (ROOT/p).is_file():reconstructed.add(p)
 assert sorted(reconstructed)==deps['local_dependency_paths'],sorted(reconstructed-set(deps['local_dependency_paths']))
 witnesses=read_json(c,'physical-witness.json');assert len(witnesses)==14
 for r in witnesses:assert z.read(r['path']).decode().splitlines()[r['line']-1].strip()==r['text'],r
 luna=read_json(c,'luna-inventory.json');comparison=read_json(c,'luna-comparison.json')
 assert len(luna['files'])==comparison['count']==10 and comparison['all_match']
 for p,r in luna['files'].items():assert sha(z.read(p))==r['sha256'] and len(z.read(p))==r['bytes'] and r['hash_unchanged_during_read']
 assert {r['path']:r['sha256'] for r in comparison['inputs']}=={p:r['sha256'] for p,r in luna['files'].items()}
 facts=read_json(c,'fixture-facts.json');assert len(facts['fixtures'])==5 and facts['original_prefix_assertions']==2112 and facts['original_materializations_in_sectionless_test']==12 and not facts['guest_execution']
 ends=[]
 for r in facts['fixtures']:
  b=z.read(r['path']);assert len(b)==r['bytes'] and sha(b)==r['sha256']
  phoff=struct.unpack_from('<Q',b,32)[0];size,count=struct.unpack_from('<HH',b,54)
  loads=[]
  for i in range(count):
   typ,flags,off,va,pa,filesz,memsz,align=struct.unpack_from('<IIQQQQQQ',b,phoff+i*size)
   if typ==1:loads.append([va,off,filesz,memsz,flags,align])
  assert loads==r['load_address_file_offset_file_bytes_memory_bytes_flags_align'] and count==r['ph_count'] and struct.unpack_from('<Q',b,24)[0]==r['entry']
  end=max(x[1]+x[2] for x in loads);assert end==r['max_required_load_file_end'];ends.append(end)
 assert ends==[1240,1240,872,872,872] and ends[0]+ends[2]==2112
 results=read_json(c,'results.json')
 expected={'baseline_head':idx['head'],'inputs':318,'source_inputs':300,'contract_inputs':18,'path_crates':10,'review_items':[f'NR{i:02}' for i in range(1,17)],'commands':11,'strict_passes':2,'original_tests':6,'new_confirmed_findings':0,'new_proposals':0,'product_implementation_changes':False,'rust_host_test_builds':1,'rv64_builds':0,'qemu_runs':0,'source_drift':[]}
 assert results==expected
 pub=json.loads((E/'publication.json').read_text());assert pub['baseline_head']==idx['head'] and len(pub['owned_documents'])==1 and len(pub['navigation'])==2
 for p,r in pub['owned_documents'].items():
  b=(ROOT/p).read_bytes();assert sha(b)==r['sha256'];assert re.findall(r'^\| (NR\d+) \|',b.decode(),re.M)==expected['review_items'];assert 'Image::at:68' in b.decode()
 cleanup=json.loads((E/'cleanup.json').read_text());assert cleanup['removed_bytes']==114359812 and cleanup['test_binary_verified_in_archive_before_delete'] and cleanup['removed_only_phase_owned_cargo_cache'] and not cleanup['cache_exists_after'] and not pathlib.Path(cleanup['path']).exists()
 drift=[];navigation=[]
 if '--current' in sys.argv:
  for p,r in pub['navigation'].items():
   s=(ROOT/p).read_text();assert sha(s.encode())==r['working_after_sha256']
   for ins in r['insertions']:
    assert s.count(ins['text'])==1;s=s.replace(ins['text'],'',1)
   assert sha(s.encode())==r['working_before_sha256'];navigation.append(p)
  for p,r in known.items():
   b=(ROOT/p).read_bytes() if (ROOT/p).is_file() else b''
   if sha(b)==r['sha256']:continue
   if p in pub['navigation']:
    s=b.decode()
    for ins in pub['navigation'][p]['insertions']:s=s.replace(ins['text'],'',1)
    assert sha(s.encode())==r['sha256'];continue
   drift.append(p)
  assert not drift,drift
 if (E/'publication-check.zip').exists():
  with zipfile.ZipFile(E/'publication-check.zip') as a:
   assert len(a.namelist())==6
   check=read_json(a,'publication-check.json')
   assert check['success'] and check['review_items']==16 and check['original_tests']==6 and check['commands']==11 and check['inputs']==318
 print(json.dumps({'success':True,'mode':'current' if '--current' in sys.argv else 'frozen','review_items':16,'original_tests':6,'inputs':318,'commands':11,'depfiles':52,'local_dependency_paths':137,'current_drift':drift,'exact_navigation':navigation}))
