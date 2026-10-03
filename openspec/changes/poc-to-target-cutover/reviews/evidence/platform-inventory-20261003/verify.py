#!/usr/bin/env python3
"""Read-only evidence reconciliation; no builds, guest runs, edits, or cleanup."""
import argparse,hashlib,json,pathlib,re,tomllib,zipfile
E=pathlib.Path(__file__).resolve().parent
R=next(p for p in E.parents if (p/'.git').exists())
sha=lambda b:hashlib.sha256(b).hexdigest()
def read(n):return json.loads((E/n).read_text())
def check(c,m):
 if not c:raise AssertionError(m)
current=argparse.ArgumentParser();current.add_argument('--current',action='store_true');current=current.parse_args().current
M=read('manifest.json');B=read('baseline.json');P=read('publication.json')
for p,h in M['members'].items():check(sha((E/p).read_bytes())==h,'member '+p)
for p,h in M['owned_documents'].items():check(sha((R/p).read_bytes())==h,'document '+p)
frozen={}
for archive,index in [('raw-inputs.zip',B['inputs']),('supplemental-inputs.zip',read('supplemental-inputs.json')),('final-context.zip',read('final-context.json'))]:
 with zipfile.ZipFile(E/archive) as z:
  check(set(z.namelist())==set(index),'archive set '+archive)
  for p in z.namelist():
   b=z.read(p);check(sha(b)==index[p],'input '+p);check(p not in frozen,'unique input '+p);frozen[p]=b
check(len(B['inputs'])==79 and len(frozen)==81,'test/final input counts')
check({p:sha(b) for p,b in frozen.items()}==read('final-inputs.json'),'final inputs')
with zipfile.ZipFile(E/'raw-execution.zip') as z:
 raw={p:z.read(p) for p in z.namelist()}
check(set(raw)==set(read('raw-execution-members.json')),'raw set')
for p,b in raw.items():check(sha(b)==read('raw-execution-members.json')[p],'raw '+p)
T=read('test-execution.json');check(T==json.loads(raw['host/run.json']),'actual test metadata')
for name in ['frozen_inputs_before','frozen_inputs_after_first','frozen_inputs_after_all']:check(T[name]==B['inputs'],'test inputs '+name)
check(not T['frozen_input_mismatches_after'],'test inputs stable')
names=[]
for i,c in enumerate(T['commands']):
 check(c['exit_code']==0,'existing command RC')
 check(raw['host/'+str(i)+'.stdout'].decode()==c['stdout'],'test stdout')
 check(raw['host/'+str(i)+'.stderr'].decode()==c['stderr'],'test stderr')
 check('--offline' in c['argv'] and c['argv'][c['argv'].index('--target')+1]=='aarch64-apple-darwin','host/offline')
 for k in ['RUSTC','RUSTDOC']:check('/stable-aarch64-apple-darwin/bin/' in c['env'][k],'pinned '+k)
 passed=re.findall(r'^test (\S+) \.\.\. ok$',c['stdout'],re.M);names+=passed
 check(len(passed)==[18,3,0][i],'actual existing count')
check(len(names)==len(set(names))==21,'21 unique tests')
I=read('inventory.json');declared={'platform::tests::'+n for _,n in I['test_inventory']['tests']}|{'platform_resource::tests::'+n for _,n in I['shared_digest_tests']['tests']}
for source,entry in [('crates/hivebase/src/platform.rs',I['test_inventory']['tests']),('crates/shared/src/platform_resource.rs',I['shared_digest_tests']['tests'])]:
 lines=frozen[source].decode().splitlines()
 actual=[]
 for i,line in enumerate(lines):
  if line.strip()=='#[test]':
   match=re.match(r'\s*fn (\w+)\(',lines[i+1]);check(match is not None,'adjacent test declaration');actual.append([i+1,match.group(1)])
 check(actual==entry,'physical test declarations '+source)
check(set(names)==declared,'actual names vs declarations')
correction=read('census-correction.json');check(correction['source_sha256']==sha(frozen['crates/shared/src/platform_resource.rs']),'census correction source')
check(correction['original']==read('inventory-original.json')['shared_digest_tests']['tests'] and correction['corrected']==I['shared_digest_tests']['tests'],'preserved census correction')
first=read('first-verification.json');check(first['exit_code']==1 and first['verifier_sha256']==sha((E/'verifier-first-attempt.py').read_bytes()) and 'actual names vs declarations' in first['stderr'],'first verifier result preserved')
export=read('qemu-export.json');dtb=raw['qemu/qemu-virt-256M-1.dtb'];check(export['returncode']==0 and len(dtb)==5044 and sha(dtb)==export['dtb_sha256']==T['external_dtb']['sha256'],'actual exported DTB')
check(T['commands'][0]['env']['SCRIPTOS_QEMU_DTB']==export['dtb_file'] and T['external_dtb']['env_set_for_platform_tests'],'external test not vacuous')
check('-bios' in export['argv'] and export['argv'][export['argv'].index('-bios')+1]=='none' and 'dumpdtb=' in export['argv'][2],'export command only')
for side in ['stdout','stderr']:check(sha(raw['qemu/qemu-export.'+side])==export[side+'_sha256'],'export '+side)
root=tomllib.loads(frozen['Cargo.lock'].decode());host=tomllib.loads(raw['host/Cargo.lock'].decode())
key=lambda p:(p['name'],p['version'],p.get('source'),p.get('checksum'))
root_pkgs={key(p) for p in root['package']};selected={key(p) for p in host['package'] if p['name']!='platform-host'}
check(selected<=root_pkgs and ('blake3','1.8.6') in {(p[0],p[1]) for p in selected},'lock versions/checksums')
check(T['copied_root_lock_sha256']==sha(frozen['Cargo.lock']) and T['lockfiles']['relevant_versions_match'],'root lock copy')
C=read('observer-construction.json');check(len(C['inputs'])==80 and all(sha(frozen[p])==h for p,h in C['inputs'].items()),'80 observer inputs')
check(sha((E/'observer.rs').read_bytes())==C['observer_sha256'],'observer source')
check(C['harness_rlib_sha256']==T['harness_rlibs'][0]['sha256'],'same actual harness rlib')
check(C['actual_frame_ledger_source']==sha(frozen['crates/hivebase/src/frame_ledger.rs']),'actual ledger source')
commands=read('commands.json');observations=read('observations.json');fixtures=read('fixture-inputs.json')
check(len(commands)==23 and len(observations)==22 and len(fixtures)==20,'observer counts')
check([c['label'] for c in commands[1:]]==[o['case'] for o in observations] and commands[0]['label']=='link','case order')
for c in commands:
 check(c['returncode']==0 and c['inputs_stable'],'observer RC/source '+c['label'])
 for side in ['stdout','stderr']:check(sha(raw['observer/'+c['label']+'.'+side])==c[side+'_sha256'],'observer output '+c['label'])
for f in fixtures:
 b=raw['fixtures/'+pathlib.Path(f['path']).name];check(sha(b)==f['sha256'] and len(b)==f['bytes'],'actual fixture '+f['case'])
for o in observations:check(json.loads(raw['observer/'+o['case']+'.stdout'])==o,'actual observation '+o['case'])
o={x['case']:x for x in observations}
for n in ['named-root','two-roots','end-hidden-resource-tail','duplicate-end','nonzero-node-padding','nonzero-property-padding','overlapping-memreserve']:check(o[n]['accepted'],'malformed admission '+n)
check(o['end-hidden-resource-tail']['enabled_ram_ranges']==1,'hidden RAM omitted')
for n in ['adjacent-ram-header-reservation','adjacent-ram-node-reservation','ram-hole-reservation-control']:check(o[n]['error']=='ReservationOutsideRam','reservation '+n)
check(o['single-ram-reservation-control']['accepted'],'reservation positive')
check(o['adjacent-ledger-control']['frames']==o['adjacent-ledger-control']['reserved']==2 and o['adjacent-ledger-control']['no_free_frame'],'adjacent actual ledger')
check(o['valid-minimal']['missing_parent_records']==2 and o['qemu-export-control']['missing_parent_records']==18,'topology omissions')
for n in ['irq-only-valid-parent','irq-only-unknown-parent']:check(o[n]['accepted'] and o[n]['interrupts']==0,'IRQ omission '+n)
check(o['irq-reg-valid-parent-control']['interrupts']==1 and o['irq-reg-unknown-parent-control']['error']=='UnknownInterruptParent','IRQ controls')
check(o['uart-inside-ram']['accepted'] and o['uart-inside-ram']['allocated_high_frame']==0xa0000000 and o['uart-inside-ram']['allocated_frame_intersects_uart'] and o['uart-inside-ram']['frame_freed'],'MMIO/RAM actual ledger projection')
check(o['uart-rounded-page-overlaps-ram']['accepted'] and o['uart-mmio-page-conflict-control']['error']=='MmioIsolationConflict','rounded owner admission')
for s in read('source-slices.json'):
 check(s['sha256']==sha(frozen[s['path']]),'slice SHA')
 check(s['text']=='\n'.join(frozen[s['path']].decode().splitlines()[s['start']-1:s['end']])+'\n','source slice')
V=read('validation/execution.json');check(V['files_sha256_before']==V['files_sha256_after'],'strict inputs stable')
check(len(V['commands'])==5 and all(c['returncode']==0 for c in V['commands']),'five strict commands')
for c in V['commands']:
 check('--strict' in c['argv'] and '--no-interactive' in c['argv'],'strict flags')
 for side in ['stdout','stderr']:check(sha((E/'validation'/c[side+'_file']).read_bytes())==c[side+'_sha256'],'strict output')
tasks=0
for n in M['changes']:
 p=R/'openspec/changes'/n;t=(p/'tasks.md').read_text();check('PROPOSED' in (p/'proposal.md').read_text(),'proposed '+n)
 check(len(re.findall(r'^- \[ \]',t,re.M))==5 and not re.search(r'^- \[[xX]\]',t,re.M),'unchecked '+n);tasks+=5
 for q in ['proposal.md','design.md','tasks.md','.openspec.yaml']:check(sha((p/q).read_bytes())==V['files_sha256_after'][str((p/q).relative_to(R))],'validated doc '+q)
report=(R/M['report']).read_text();check(len(re.findall(r'^\| I\d\d \|',report,re.M))==28,'28 clauses')
for n in [M['report']]+list(M['owned_documents']):
 p=R/n
 for link in re.findall(r'\]\(([^)]+)\)',p.read_text()):
  if not link.startswith(('http:','https:','#')):check((p.parent/link.split('#')[0]).exists(),'local link '+n+': '+link)
if current:
 def original(n):
  b=(R/n).read_bytes()
  for op in P['operations']:
   if op['path']==n:check(b.count(op['block'].encode())==1,'owned block '+n);b=b.replace(op['block'].encode(),b'',1)
  return b
 for p,h in read('final-inputs.json').items():check(sha(original(p))==h,'current input '+p)
 for p,h in B['foreign_tracked'].items():check(sha(original(p))==h,'foreign '+p)
 for c in read('cleanup.json'):check(not pathlib.Path(c['path']).exists(),'owned cache absent')
print(json.dumps({'clauses':28,'test_time_inputs':79,'observer_inputs':80,'final_inputs':81,'existing_unique_tests':21,'dtb_fixtures':20,'actual_observations':22,'observer_commands':23,'strict_commands':5,'changes':4,'unchecked_tasks':tasks,'raw_members':len(raw)}))
