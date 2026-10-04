#!/usr/bin/env python3
"""Read-only independent QA of the AnonymousMemory recheck publication."""
import datetime, hashlib, io, json, pathlib, re, subprocess, sys, tarfile, zipfile
ROOT=pathlib.Path(__file__).resolve().parents[5]
E=ROOT/'openspec/changes/poc-to-target-cutover/reviews/evidence/anonymous-memory-contract-recheck-20261005'
REPORT=ROOT/'openspec/changes/poc-to-target-cutover/reviews/20261005-anonymous-memory-contract-recheck.md'
README=ROOT/'openspec/changes/README.md'; PLAN=ROOT/'openspec/changes/poc-to-target-cutover/plan.md'
OUT=pathlib.Path(__file__).resolve().parent
errors=[]
def bad(s): errors.append(s)
def sha(b): return hashlib.sha256(b).hexdigest()
def read_json(b): return json.loads(b)
manifest=read_json((E/'manifest.json').read_bytes()); archive=(E/manifest['archive']['file']).read_bytes()
outer={'bytes':len(archive),'sha256':sha(archive),'expected_bytes':manifest['archive']['bytes'],'expected_sha256':manifest['archive']['sha256'],'match':len(archive)==manifest['archive']['bytes'] and sha(archive)==manifest['archive']['sha256']}
if not outer['match']: bad('outer tar hash/size mismatch')
with tarfile.open(fileobj=io.BytesIO(archive),mode='r:gz') as tf:
 members=tf.getmembers(); files={m.name:tf.extractfile(m).read() for m in members if m.isfile()}
expected={x['path']:x for x in manifest['files']}; missing=sorted(set(expected)-set(files)); extra=sorted(set(files)-set(expected)); mismatched=[]
for p,r in expected.items():
 b=files.get(p)
 if b is not None and (len(b)!=r['bytes'] or sha(b)!=r['sha256']): mismatched.append(p)
if len(members)!=650 or len(files)!=650 or missing or extra or mismatched: bad('archive members or per-member manifest verification mismatch')
checks={'archive':{'bytes':outer['bytes'],'sha256':outer['sha256'],'members':len(files),'expected_members':650,'missing':missing,'extra':extra,'mismatched':mismatched,'match':outer['match'] and not missing and not extra and not mismatched}}
# Verify key sidecars' identity against their archive publications.
for diskname,member in [('inventory.json','inventory.json'),('source.json','publication/source.json'),('summary.json','publication/summary.json'),('host-execution.json','host/observations/execution.json'),('compile-summary.json','target-check/summary.json'),('formal-artifacts.json','formal-callers/artifacts.json'),('owner-reconciliation.json','reading/owner-source-reconciliation.json')]:
 if member not in files: bad('expected archive member missing '+member)
 elif (E/diskname).read_bytes()!=files[member]: bad(f'sidecar/archive mismatch {diskname} <> {member}')
source=read_json(files['publication/source.json']); inventory=read_json(files['inventory.json']); host=read_json(files['host/observations/execution.json']); summary=read_json(files['publication/summary.json'])
source_bad=[]
for r in source['files']:
 b=files.get(r['file'])
 if b is None or len(b)!=r['bytes'] or sha(b)!=r['sha256']: source_bad.append(r['path'])
extra_target='target-check/scriptos-rv64.json'; targetmeta=read_json(files['target-check/summary.json'])['target_input']; tb=files.get(extra_target)
target_ok=bool(tb is not None and len(tb)==targetmeta['bytes'] and sha(tb)==targetmeta['sha256'])
if source['source_count']!=570 or len(source['files'])!=570 or len({r['path'] for r in source['files']})!=570 or source_bad or not target_ok: bad('frozen source or target JSON mismatch')
all_records=inventory['source_rows']+inventory['changed_snapshot_records'];label_n=len({(r['snapshot'],r['path']) for r in all_records});rev_n=len({(r['revision'],r['path']) for r in all_records})
if len(all_records)!=580 or label_n!=580 or rev_n!=578: bad('snapshot label / revision-path reconciliation mismatch')
# Check each owner/fix input row against archived file contents.
inv_bad=[]
for r in all_records:
 b=files.get(r['file'])
 if b is None or len(b)!=r['bytes'] or sha(b)!=r['sha256']: inv_bad.append(r['file'])
if inv_bad: bad('inventory snapshot hash mismatch')
# Check repeated revision/path cases are byte-identical and exactly heap + memory.
rev_map={}
for r in all_records: rev_map.setdefault((r['revision'],r['path']),[]).append(r)
dup={p:rs for (_,p),rs in rev_map.items() if len(rs)>1}
if set(dup)!={'crates/runtime-native/src/heap.rs','crates/runtime-native/src/memory.rs'} or any(len(rs)!=2 or files[rs[0]['file']]!=files[rs[1]['file']] for rs in dup.values()): bad('expected heap/memory duplicate snapshots do not reconcile')
# Host raw test lines, including Rust's optional should-panic suffix.
pat=re.compile(r'^test (.*?) \.\.\. (ok|FAILED|ignored)\s*$',re.M); groups=[]; observed=[]
for run in host['test_runs']:
 out=files['host/observations/'+run['stdout_file']].decode('utf8','replace'); parsed=[(n.removesuffix(' - should panic'),s) for n,s in pat.findall(out)]
 stored=[(x['name'],x['status']) for x in run['records']]
 totals=re.findall(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;',out)
 if parsed!=stored or len(totals)!=1 or tuple(map(int,totals[0]))!=(len(parsed),0,0): bad('test stdout/identity/status mismatch '+run['name'])
 groups.append({'name':run['name'],'executions':len(parsed),'parsed':len(parsed),'summary':totals[0] if totals else None,'returncode':run['returncode']})
 package,target_name=('shared','lib') if run['name'].startswith('02-') else ('scriptos-system-services','scriptos-pm') if run['name'].startswith('05-') else ('scriptos-system-services','lib') if run['name'].startswith('04-') else ('runtime-native','lib')
 observed += [(package,target_name,n) for n,s in parsed]
unique=set(observed); hist=summary['historic_host54']; old={(x['package'],x['target'],x['name']) for x in hist['identities']}
if len(observed)!=302 or len(unique)!=287 or len(old)!=54 or not old<=unique: bad('host execution/unique/original54 counts mismatch')
# Four target compile-only fixtures: both unsafe safe-calls precisely E0133; two controls RC0.
commands=read_json(files['target-check/commands.json']); labels={'raw-safe','anonymous-safe','raw-legal','pure-constructor'}; fc=[c for c in commands if c['label'] in labels]
expected={'raw-safe':101,'anonymous-safe':101,'raw-legal':0,'pure-constructor':0}
if len(fc)!=4 or {c['label']:c['returncode'] for c in fc}!=expected: bad('fixture command return codes mismatch')
fixture_rows=[]
for c in fc:
 label=c['label']; errors_found=[]
 for line in files[f'target-check/{label}.stdout'].decode('utf8','replace').splitlines():
  try:o=json.loads(line)
  except ValueError:continue
  if o.get('reason')=='compiler-message' and o.get('message',{}).get('level')=='error': errors_found.append(o['message'])
 codes=[e.get('code',{}).get('code') for e in errors_found]
 if label in ('raw-safe','anonymous-safe') and codes!=['E0133']:bad('expected exact E0133 not found for '+label)
 if label in ('raw-legal','pure-constructor') and codes:bad('unexpected errors in control '+label)
 fixture_rows.append({'label':label,'returncode':c['returncode'],'diagnostic_codes':codes,'started_utc_present':bool(c.get('started_utc')),'finished_utc_present':bool(c.get('finished_utc'))})
# Two ELF artifacts are checked by bytes, SHA and ELF64/RISC-V header.
fa=read_json(files['formal-callers/artifacts.json']); elfs=[]
for r in fa['artifacts']:
 b=files['formal-callers/'+r['file']]; ok=len(b)==r['bytes'] and sha(b)==r['sha256'] and b[:6]==b'\x7fELF\x02\x01' and int.from_bytes(b[18:20],'little')==243
 if not ok:bad('ELF manifest mismatch '+r['file'])
 elfs.append({'file':r['file'],'bytes':len(b),'sha256':sha(b),'elf64_riscv':ok})
if len(elfs)!=2:bad('expected two actual RV64 ELF artifacts')
# Owner ZIP checks are inert data only.
owner=read_json(files['reading/owner-source-reconciliation.json']); ob=files['reading/owner.zip']
with zipfile.ZipFile(io.BytesIO(ob)) as z: znames=z.namelist(); ziptest=z.testzip()
if len(ob)!=51493 or sha(ob)!=owner['zip_sha256'] or len(znames)!=30 or ziptest is not None or owner['declared_inputs']!=489 or owner['repository_inputs']!=486 or owner['fixture_inputs']!=3:bad('owner ZIP/input reconciliation mismatch')
# Report scope, clauses and line facts.
report=REPORT.read_text(); clause_ids=re.findall(r'^\| AM(\d{2}) \|',report,re.M)
if clause_ids!=[f'{i:02}' for i in range(1,13)]:bad('AM clause IDs not AM01-AM12 exactly once/in order')
for marker in ['R1','R2','R3','R4']:
 if not re.search(r'\| AM\d{2} \|[^\n]*'+marker,report):bad('report does not map '+marker)
mem=files['host/source/crates/runtime-native/src/memory.rs'].decode().splitlines();heap=files['host/source/crates/runtime-native/src/heap.rs'].decode().splitlines()
memline=mem[188] if len(mem)>=189 else None; heap_polls=[(i,l.strip()) for i,l in enumerate(heap,1) if 'pub fn poll(' in l]
if not memline or 'pub unsafe fn poll' not in memline or not any('pub fn poll(' in l for _,l in heap_polls):bad('frozen memory/heap poll declarations mismatch')
# Contract docs preserve explicit unsafe poll + heap-owner boundary.
contract=files['inputs/fix/openspec/changes/native-trap-rust-safety-boundary/evidence/20261005-anonymous-memory-execution-contract.md'].decode('utf8','replace')
follow=files['inputs/fix/openspec/changes/native-trap-rust-safety-boundary/followups/20261005-anonymous-memory-execution-contract.md'].decode('utf8','replace')
r_tasks=re.findall(r'^- \[x\] R[1-4] .*$',follow,re.M)
if len(r_tasks)!=4 or 'AnonymousMemory::poll` is now `unsafe`' not in contract or 'NativeHeap::new' not in contract:bad('original contract/follow-up R1-R4 declaration mismatch')
# Public report links and publication/nav exact text.
link_targets=[]
for url in re.findall(r'\[[^\]]*\]\(([^)]+)\)',report):
 if re.match(r'^[a-zA-Z][a-zA-Z0-9+.-]*:',url) or url.startswith('#'):continue
 path=url.split('#',1)[0]; target=(REPORT.parent/path).resolve(); exists=target.exists();link_targets.append({'url':url,'resolved':str(target.relative_to(ROOT)) if target.is_relative_to(ROOT) else str(target),'exists':exists})
 if not exists:bad('broken report link '+url)
pub=read_json((E/'publication.json').read_bytes()); expected_report=pub['owned_documents'][str(REPORT.relative_to(ROOT))]['sha256']; current_report_sha=sha(REPORT.read_bytes())
if current_report_sha!=expected_report:bad('owned report SHA mismatch')
READMEtxt=README.read_text(); PLANtxt=PLAN.read_text(); nav_results={}
nav_link_targets=[]
for pth,doc in [(README,READMEtxt),(PLAN,PLANtxt)]:
 spec=pub['navigation'][str(pth.relative_to(ROOT))]; results=[]; nav_texts=[]
 for repl in spec.get('replacements',[]):
  results.append({'kind':'replacement','new_present':repl['new'] in doc,'old_present':repl['old'] in doc}); nav_texts.append(repl['new'])
 for ins in spec.get('insertions',[]):
  results.append({'kind':'insertion','text_present':ins['text'] in doc}); nav_texts.append(ins['text'])
 nav_results[str(pth.relative_to(ROOT))]=results
 if any(not r.get('new_present',r.get('text_present',False)) or r.get('old_present',False) for r in results):bad('publication navigation bytes do not match '+str(pth.relative_to(ROOT)))
 for text in nav_texts:
  for url in re.findall(r'\[[^\]]*\]\(([^)]+)\)',text):
   if re.match(r'^[a-zA-Z][a-zA-Z0-9+.-]*:',url) or url.startswith('#'):continue
   target=(pth.parent/url.split('#',1)[0]).resolve(); exists=target.exists(); nav_link_targets.append({'document':str(pth.relative_to(ROOT)),'url':url,'resolved':str(target.relative_to(ROOT)) if target.is_relative_to(ROOT) else str(target),'exists':exists})
   if not exists:bad('broken navigation link '+str(pth.relative_to(ROOT))+': '+url)
# Current physical source line and status: compare exact frozen bytes, report current SHA separately.
cur_mem=(ROOT/'crates/runtime-native/src/memory.rs').read_bytes(); frozen_mem=files['host/source/crates/runtime-native/src/memory.rs']; curlines=cur_mem.decode().splitlines(); current_line=curlines[188] if len(curlines)>=189 else None
if current_line!=memline:bad('current memory.rs line 189 differs from frozen line 189')
head=subprocess.run(['git','rev-parse','HEAD'],cwd=ROOT,stdout=subprocess.PIPE,check=True,text=True).stdout.strip(); staged=subprocess.run(['git','diff','--cached','--name-only'],cwd=ROOT,stdout=subprocess.PIPE,check=True,text=True).stdout.splitlines()
round_paths=set(inventory.get('changed_paths',[]))|{str(REPORT.relative_to(ROOT)),str(README.relative_to(ROOT)),str(PLAN.relative_to(ROOT))}
staged_overlap=sorted(round_paths&set(staged))
if staged_overlap:bad('this review round has staged paths: '+','.join(staged_overlap))
hist=read_json((E/'validation-history.json').read_bytes());hist_ok=len(hist['attempts'])==4 and [x['returncode'] for x in hist['attempts']]==[1,1,1,0] and all(x.get('product_commands_rerun') is False for x in hist['attempts'])
if not hist_ok:bad('validation history does not describe three local failures and final pass')
result={'success':not errors,'evidence_dir':str(E.relative_to(ROOT)),'portable_verifier':json.loads((OUT/'verifier-execution.json').read_text()),'portable_verifier_stdout':(OUT/'verifier.stdout').read_text().strip(),'checks':{'manifest':checks['archive'],'input_counts':{'source_records':len(source['files']),'source_unique_paths':len({x['path'] for x in source['files']}),'target_json':extra_target,'target_bytes':len(tb),'target_sha256':sha(tb),'total':len(source['files'])+1,'snapshot_labels':label_n,'revision_path_pairs':rev_n,'inventory_snapshot_hash_mismatches':inv_bad,'duplicate_paths':{k:len(v) for k,v in dup.items()}},'host':{'executions':len(observed),'unique':len(unique),'passed':sum(x['status']=='ok' for run in host['test_runs'] for x in run['records']),'ignored':sum(x['status']=='ignored' for run in host['test_runs'] for x in run['records']),'failed':sum(x['status']=='FAILED' for run in host['test_runs'] for x in run['records']),'groups':groups,'historic_host54':len(old),'historic_host54_covered':len(old&unique)},'fixtures':fixture_rows,'elfs':elfs,'owner_zip':{'bytes':len(ob),'sha256':sha(ob),'members':len(znames),'declared_inputs':owner['declared_inputs'],'repository_inputs':owner['repository_inputs'],'fixture_inputs':owner['fixture_inputs']},'report':{'sha256':current_report_sha,'expected_sha256':expected_report,'am_ids':clause_ids,'poll_line_189':memline,'heap_safe_poll_lines':heap_polls,'followup_r_tasks':len(r_tasks),'followup_r_text':r_tasks,'links':link_targets,'navigation':nav_results,'navigation_local_links':nav_link_targets,'validation_history':{'attempts':len(hist['attempts']),'returncodes':[x['returncode'] for x in hist['attempts']],'all_no_product_reruns':hist_ok}},'git':{'head':head,'cached_paths_count':len(staged),'round_staged_overlap':staged_overlap,'memory_rs_current_sha256':sha(cur_mem),'memory_rs_frozen_sha256':sha(frozen_mem),'line189_current':current_line}},'errors':errors,'scope':'Read-only archive/report/navigation/index QA; no Cargo, product tests, signing, guest, or QEMU.'}
(OUT/'qa.json').write_text(json.dumps(result,ensure_ascii=False,indent=2)+'\n')
md=['# AnonymousMemory contract recheck publication QA','',f"Result: **{'PASS' if result['success'] else 'FAIL'}**",'',f"Portable verifier RC: {result['portable_verifier']['returncode']}; {result['portable_verifier_stdout']}",f"Archive: {len(files)} members verified; 570 frozen source paths plus target JSON = 571; 580 snapshot labels / 578 revision-path pairs.",f"Host: {len(observed)} executions / {len(unique)} unique; {result['checks']['host']['passed']} pass, {result['checks']['host']['failed']} fail, {result['checks']['host']['ignored']} ignored; prior host54 coverage {len(old&unique)}/54.",f"Fixtures: 2 exact E0133 compile rejects and 2 RC0 controls. ELF: {len(elfs)} verified. Owner ZIP: {len(ob)} bytes, {len(znames)} members, {owner['declared_inputs']} declared inputs.",f"Report: {len(clause_ids)} AM items; frozen `memory.rs:189` is `{memline.strip()}`; safe heap poll declarations at {heap_polls}.",f"Publication/navigation local links: {len(link_targets)+len(nav_link_targets)} resolved, all present.",f"Validation history: {len(hist['attempts'])} local verifier attempts (three RC1, final RC0); all record no product command rerun. Staged paths overlapping this round: {staged_overlap}.",'','No source, original task, evidence, report, or navigation files were modified by this QA.','']
if errors:md+=['Findings:','']+['- '+e for e in errors]+['']
(OUT/'qa.md').write_text('\n'.join(md))
print(json.dumps({'success':result['success'],'errors':errors,'members':len(files),'source_total':len(source['files'])+1,'labels':label_n,'revision_paths':rev_n,'host':len(observed),'unique':len(unique),'AM':len(clause_ids),'links':len(link_targets),'staged_overlap':staged_overlap},ensure_ascii=False))
if errors:sys.exit(1)
