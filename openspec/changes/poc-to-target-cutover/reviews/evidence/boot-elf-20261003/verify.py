#!/usr/bin/env python3
"""Read-only reconciliation. Does not build, execute guests, edit, or clean files."""
import argparse,hashlib,json,pathlib,re,tomllib,zipfile
E=pathlib.Path(__file__).resolve().parent;R=next(p for p in E.parents if (p/'.git').exists())
sha=lambda b:hashlib.sha256(b).hexdigest()
def read(n):return json.loads((E/n).read_text())
def check(c,m):
 if not c:raise AssertionError(m)
a=argparse.ArgumentParser();a.add_argument('--current',action='store_true');current=a.parse_args().current
M=read('manifest.json');B=read('baseline.json');P=read('publication.json')
for p,h in M['members'].items():check(sha((E/p).read_bytes())==h,'member '+p)
for p,h in M['owned_documents'].items():check(sha((R/p).read_bytes())==h,'owned document '+p)
frozen={}
for zname,iname in [('frozen-inputs.zip','baseline.json'),('followup-inputs.zip','followup-inputs.json'),('cli-inputs.zip','cli-inputs.json')]:
 d=read(iname);d=d.get('inputs',d)
 with zipfile.ZipFile(E/zname) as z:
  check(set(z.namelist())==set(d),'exact frozen set')
  for p,h in d.items():
   b=z.read(p);check(sha(b)==h and p not in frozen,'frozen '+p);frozen[p]=b
check(len(B['inputs'])==94 and len(frozen)==102,'94 test/102 final inputs')
check(read('final-inputs.json')=={p:sha(b) for p,b in frozen.items()},'final frozen index')
I=read('inventory.json')
for f in I['physical_files']:
 check(sha(frozen[f['path']])==f['sha256'],'inventory SHA')
 lines=frozen[f['path']].decode().splitlines()
 for t in f.get('source_tests',[]):
  check(lines[t['attribute_line']-1].strip()=='#[test]','actual test attribute')
  check(re.search(r'fn\s+'+re.escape(t['name'])+r'\(',lines[t['function_line']-1]),'actual function name')
with zipfile.ZipFile(E/'raw-execution.zip') as z:raw={p:z.read(p) for p in z.namelist()}
check(len(raw)==112 and {p:sha(b) for p,b in raw.items()}==read('raw-members.json'),'112 raw members')
runs=[json.loads(raw['host/run-%02d.json'%n]) for n in range(1,23)]
check(all(c['input_hashes_before_match'] and c['input_hashes_after_match'] and not c['changed_inputs'] for c in runs),'all recorded source checks')
names=[];ignored=[]
for n,count in [(17,32),(19,5),(20,12)]:
 c=runs[n-1];s=raw['host/'+c['stdout_file']].decode();check(c['returncode']==0,'actual test RC')
 check('--offline' in c['argv'] and '--locked' in c['argv'] and c['argv'][c['argv'].index('--target')+1]=='aarch64-apple-darwin','locked offline host')
 passed=re.findall(r'^test (\S+) \.\.\. ok$',s,re.M);check(len(passed)==count,'actual test count');names+=passed
 ignored+=re.findall(r'^test (\S+) \.\.\. ignored.*$',s,re.M)
selected=['elf_page_template','kernel_elf','root_elf','kernel_bootstrap','boot_root'];declared={}
for f in I['physical_files']:
 p=pathlib.Path(f['path']);module=p.stem
 if str(p) not in ['crates/packaging/src/'+n+'.rs' for n in selected]+['crates/shared/src/boot_kernel.rs','crates/shared/src/boot_root.rs']:continue
 for t in f['source_tests']:declared[module+'::tests::'+t['name']]=(f['path'],t)
check(len(declared)==50 and len(names)==len(set(names))==49 and len(ignored)==1,'49 unique pass/1 ignored declarations')
check(set(names+ignored)==set(declared),'actual exact names vs frozen declarations')
for n in ignored:
 p,t=declared[n];lines=frozen[p].decode().splitlines();check(any('#[ignore' in line for line in lines[t['attribute_line']-1:t['function_line']-1]),'physical ignored declaration')
root=tomllib.loads(frozen['Cargo.lock'].decode())['package'];host=tomllib.loads(raw['construction/baseline-harness-Cargo.lock'].decode())['package']
key=lambda p:(p['name'],p['version'],p.get('source'),p.get('checksum'))
check({key(p) for p in host if p['name']!='boot-elf-host'}<={key(p) for p in root},'exact lock tuple subset')
check(json.loads(raw['host/run-14.stdout'])['root_member_match'],'actual lock comparison')
check([(n,c['returncode']) for n,c in enumerate(runs,1) if c['returncode']!=0]==[(6,101),(8,1),(15,101),(18,101),(22,1)],'preserved actual failures')
S=read('host-summary.json');check(S['passed_names']==names and S['ignored_names']==ignored and S['raw_commands']==22,'normalized summary')
O=read('observations.json');stdout=raw['observer/observer-run-1.stdout'].decode();actual=[json.loads(m) for m in re.findall(r'OBS (\{[^\n]+\})',stdout)]
check(len(actual)==len(O)==13,'13 raw observations')
for x,y in zip(actual,O):check(x=={k:v for k,v in y.items() if k!='root_kernel_abi_revision'},'actual observation '+x['case'])
o={x['case']:x for x in O};F=read('observation-files.json')
check(len(F)==31,'31 actual artifact files')
for n,h in F.items():check(sha(raw['observations/'+n])==h,'artifact SHA '+n)
for x in O:
 n=x['case'];elf=raw['observations/'+n+'.elf'];check(len(elf)==x['input_bytes'],'ELF bytes')
 if x['accepted']:
  plan=raw['observations/'+n+'.plan'];im=raw['observations/'+n+'.image'];check(len(im)==x['image_bytes'],'image bytes')
  if not x['kernel']:check(int.from_bytes(plan[20:24],'little')==x['root_kernel_abi_revision']==10,'actual Root ABI')
  check(plan[:8] in [b'SOSKERN1',b'SOSRIMG3'],'canonical plan magic')
 if x['kernel']:
  offs=[int.from_bytes(elf[0x9000+72+i*24+8:0x9000+72+i*24+16],'little') for i in range(2,8)]
  check(offs==x['boundary_offsets'] and all(b&7==0 for b in offs)==x['entry_alignment_predicate'],'actual raw boundary values')
for n in ['formal-got-start-unaligned','formal-got-end-unaligned','formal-data-end-unaligned','formal-rela-unaligned']:check(o[n]['accepted'] and not o[n]['entry_alignment_predicate'],'host/runtime boundary mismatch '+n)
check(o['formal-rela-aligned-shift-control']['accepted'] and o['formal-rela-aligned-shift-control']['entry_alignment_predicate'],'aligned shift')
check(o['formal-short-target-control']['error']=='InvalidRelocation','short target rejection')
check(o['root-known-memory-ceiling']['error']=='Plan(Decode(InvalidMapping))' and o['root-known-memory-ceiling']['largest_requested_allocation']==67117056,'actual late memory admission')
check(o['root-known-count-ceiling']['error']=='InvalidPolicy' and o['root-known-count-ceiling']['largest_requested_allocation']==32768,'actual late count admission')
check(o['root-entry-zero-tail']['accepted'] and o['root-entry-zero-tail']['entry_prefix']==[0,0] and o['root-entry-odd-control']['error']=='Plan(Decode(InvalidEntry))','entry observation/control')
run=json.loads(raw['observer/observer-run-1.json']);check(run['returncode']==0 and not run['changed_inputs'] and run['inputs_before']==B['inputs'],'actual observer run')
check(run['observer_sha256']==sha((E/'observer.rs').read_bytes()) and run['stdout_sha256']==sha(raw['observer/observer-run-1.stdout']) and run['stderr_sha256']==sha(raw['observer/observer-run-1.stderr']),'observer source/output')
check(run['harness_before']==run['harness_after'] and all(sha(raw['observer-harness/'+p])==h for p,h in run['harness_before'].items()),'observer harness')
C=read('extraction-correction.json');check(C['original_count']==len(read('observations-first-extraction.json'))==12 and C['corrected_count']==13 and C['no_reexecution'],'extraction correction')
check(C['original_sha256']==sha((E/'observations-first-extraction.json').read_bytes()) and C['actual_stdout_sha256']==run['stdout_sha256'],'original extraction retained')
for s in read('source-slices.json'):
 check(s['sha256']==sha(frozen[s['path']]) and s['text']=='\n'.join(frozen[s['path']].decode().splitlines()[s['start']-1:s['end']])+'\n','physical source slice')
V=read('validation/execution.json');check(V['files_sha256_before']==V['files_sha256_after'] and len(V['commands'])==4,'strict inputs')
for c in V['commands']:
 check(c['returncode']==0 and '--strict' in c['argv'] and '--no-interactive' in c['argv'],'strict command')
 for side in ['stdout','stderr']:check(sha((E/'validation'/c[side+'_file']).read_bytes())==c[side+'_sha256'],'strict output')
for n in M['new_changes']:
 p=R/'openspec/changes'/n;check('PROPOSED' in (p/'proposal.md').read_text(),'proposed change')
 check(len(re.findall(r'^- \[ \]',(p/'tasks.md').read_text(),re.M))==5 and not re.search(r'^- \[[xX]\]',(p/'tasks.md').read_text(),re.M),'five unchecked tasks')
old=frozen['openspec/changes/native-interface-state-reconciliation/tasks.md'].decode();new=(R/'openspec/changes/native-interface-state-reconciliation/tasks.md').read_text()
check(re.findall(r'^- (\[[ xX]\])',old,re.M)==re.findall(r'^- (\[[ xX]\])',new,re.M),'existing task checkmarks unchanged')
report=(R/M['report']).read_text();check(len(re.findall(r'^\| E\d\d \|',report,re.M))==26,'26 task/spec clauses')
for n in M['owned_documents']:
 p=R/n
 for link in re.findall(r'\]\(([^)]+)\)',p.read_text()):
  if not link.startswith(('https:','http:','#')):check((p.parent/link.split('#')[0]).exists(),'document link '+n+' '+link)
cleanup=read('cleanup.json');check(cleanup['removed'] and not pathlib.Path(cleanup['path']).exists(),'owned cache removed')
if current:
 for p,b in frozen.items():
  if p in M['owned_documents']:continue
  if p in P['candidates']:check(sha((R/p).read_bytes())==P['candidates'][p]['working_sha256'],'current navigation');continue
  check(sha((R/p).read_bytes())==sha(b),'current input '+p)
 for p,h in B['foreign_tracked'].items():
  b=(R/p).read_bytes()
  if p in P['insertions']:
   s=P['insertions'][p].encode();check(b.count(s)==1,'single own insertion');b=b.replace(s,b'',1)
  check(sha(b)==h,'foreign edits preserved '+p)
print(json.dumps({'clauses':26,'test_time_inputs':94,'final_inputs':102,'unique_existing_pass':49,'ignored':1,'observer_cases':13,'artifact_files':31,'raw_members':112,'strict_commands':4,'new_changes':2,'new_unchecked_tasks':10,'foreign_tracked_preserved':34},ensure_ascii=False))
