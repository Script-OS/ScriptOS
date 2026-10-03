#!/usr/bin/env python3
"""Read-only audit evidence reconciliation; no builds, tests, writes, or cleanup."""
import argparse, hashlib, json, pathlib, re, subprocess, zipfile

E=pathlib.Path(__file__).resolve().parent
R=next(p for p in E.parents if (p/'.git').exists())
def sha(b):return hashlib.sha256(b).hexdigest()
def read(n):return json.loads((E/n).read_text())
def check(condition,message):
 if not condition:raise AssertionError(message)
args=argparse.ArgumentParser();args.add_argument('--current',action='store_true');current=args.parse_args().current
manifest=read('manifest.json');baseline=read('baseline.json');publication=read('publication.json')
for n,digest in manifest['members'].items():check(sha((E/n).read_bytes())==digest,'member '+n)
for n,digest in manifest['owned_documents'].items():check(sha((R/n).read_bytes())==digest,'owned document '+n)
with zipfile.ZipFile(E/'raw-inputs.zip') as z:
 check(set(z.namelist())==set(baseline['inputs']),'input member set')
 frozen={n:z.read(n) for n in z.namelist()}
 for n,b in frozen.items():check(sha(b)==baseline['inputs'][n],'frozen input '+n)
with zipfile.ZipFile(E/'raw-execution.zip') as z:
 raw={n:z.read(n) for n in z.namelist()}
 check(set(raw)==set(read('raw-execution-members.json')),'raw member set')
 for n,b in raw.items():check(sha(b)==read('raw-execution-members.json')[n],'raw '+n)
 check(json.loads(raw['shared-tests/run.json'])==read('test-execution.json'),'test execution copy')
 first=json.loads(raw['first-link/commands.json']);check(len(first)==1 and first[0]['returncode']==1,'first failed link')
 check(b'E0425' in raw['first-link/link.stderr'],'first error preserved')
test=read('test-execution.json');inventory=read('inventory.json')
check(test['returncode']==0,'test RC');check(test['source_sha256_before']==test['source_sha256_after'],'test source stability')
names=re.findall(r'^test (\S+) \.\.\. ok$',raw['shared-tests/stdout.log'].decode(),re.M)
decls=[x['name'] for k in ['shared_identity_membership','shared_assembly_data_grant'] for x in inventory['exact_existing_test_declarations'][k]]
check(len(names)==len(set(names))==16 and set(names)==set(decls)==set(test['passed_test_names_unique']),'16 exact tests')
for k in ['RUSTC','RUSTDOC']:check('/stable-aarch64-apple-darwin/bin/' in test['explicit_environment'][k],'pinned '+k)
commands=read('commands.json');observations=read('observations.json');check(len(commands)==9 and len(observations)==8,'final command/observation count')
check(all(c['returncode']==0 and c['inputs_stable'] for c in commands),'final RC/input stability')
check([c['label'] for c in commands[1:]]==[o['case'] for o in observations],'observer case order')
for o in observations:check(json.loads(raw['final-observer/'+o['case']+'.stdout'])==o,'raw observation '+o['case'])
source=(E/'observer.rs').read_text();construction=read('observer-construction.json')
check(sha(source.encode())==construction['observer_sha256'],'observer SHA')
for n in construction['embedded_exact_sources']:check(frozen[n].decode() in source,'exact embedded source '+n)
for n in construction['constants']:
 match=re.search(r'pub const '+n+r': usize = [^;]+;',frozen[construction['constant_source']].decode())
 check(match and match.group() in source,'constant '+n)
for s in read('source-slices.json'):
 check(s['sha256']==baseline['inputs'][s['path']],'slice file SHA')
 check(s['text']=='\n'.join(frozen[s['path']].decode().splitlines()[s['start']-1:s['end']])+'\n','slice '+s['path'])
by_case={o['case']:o for o in observations}
check(by_case['clean-create']['err']==9 and by_case['clean-create']['free_bytes']>0,'false NoSpace')
check(by_case['present-B-create']['id']==2,'B-present control')
check(by_case['switch-probe']['err']==4 and by_case['switch-probe']['foreground']==0,'switch refusal control')
check(by_case['generation-reuse']['distinct'],'generation control')
check(by_case['scatter-append']['invariant'] and not by_case['scatter-then-contiguous']['invariant'],'scatter comparison')
check(by_case['scatter-shrink-reuse']['mapping_points_to_reused'],'stale modeled mapping')
check(not by_case['restart-lower-hole']['same_hpa'] and by_case['restart-lower-hole']['returned_id']==2,'restart counterexample')
validation=read('validation/execution.json');check(len(validation['commands'])==4 and all(c['returncode']==0 for c in validation['commands']),'strict commands')
changes=manifest['changes']
for c in changes:
 p=R/'openspec/changes'/c
 check('PROPOSED' in (p/'proposal.md').read_text(),'proposed '+c)
 t=(p/'tasks.md').read_text();check(len(re.findall(r'^- \[ \]',t,re.M))==5 and not re.search(r'^- \[[xX]\]',t,re.M),'unchecked '+c)
report=(R/manifest['report']).read_text();check(len(re.findall(r'^\| W\d\d \|',report,re.M))==24,'24 clauses')
if current:
 for n,digest in baseline['inputs'].items():
  value=(R/n).read_bytes()
  for op in publication['operations']:
   if op['path']==n:check(value.count(op['block'].encode())==1,'input insertion '+n);value=value.replace(op['block'].encode(),b'',1)
  check(sha(value)==digest,'current input '+n)
 for n,digest in baseline['foreign_tracked'].items():
  value=(R/n).read_bytes()
  for op in publication['operations']:
   if op['path']==n:check(value.count(op['block'].encode())==1,'foreign insertion '+n);value=value.replace(op['block'].encode(),b'',1)
  check(sha(value)==digest,'foreign preserved '+n)
 for c in read('cleanup.json'):check(not pathlib.Path(c['path']).exists(),'owned cleanup '+c['path'])
print(json.dumps({'clauses':24,'inputs':len(frozen),'actual_unique_tests':16,'source_embedded_modeled_observations':8,'raw_members':len(raw),'source_slices':len(read('source-slices.json')),'strict_commands':4,'changes':len(changes)},ensure_ascii=False))
