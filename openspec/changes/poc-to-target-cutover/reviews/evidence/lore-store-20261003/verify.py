#!/usr/bin/env python3
"""Read-only evidence reconciliation. No builds, tests, edits or cleanup."""
import argparse,difflib,hashlib,io,json,pathlib,re,zipfile
E=pathlib.Path(__file__).resolve().parent
R=next(p for p in E.parents if (p/'.git').exists())
def sha(b):return hashlib.sha256(b).hexdigest()
def read(n):return json.loads((E/n).read_text())
def check(c,m):
 if not c:raise AssertionError(m)
parser=argparse.ArgumentParser();parser.add_argument('--current',action='store_true');current=parser.parse_args().current
M=read('manifest.json');B=read('baseline.json');P=read('publication.json')
for n,h in M['members'].items():check(sha((E/n).read_bytes())==h,'member '+n)
for n,h in M['owned_documents'].items():check(sha((R/n).read_bytes())==h,'owned '+n)
with zipfile.ZipFile(E/'raw-inputs.zip') as z:
 frozen={n:z.read(n) for n in z.namelist()}
 check(set(frozen)==set(B['inputs']),'frozen member set')
 for n,b in frozen.items():check(sha(b)==B['inputs'][n],'frozen '+n)
with zipfile.ZipFile(E/'raw-execution.zip') as z:
 raw={n:z.read(n) for n in z.namelist()}
 check(set(raw)==set(read('raw-execution-members.json')),'raw member set')
 for n,b in raw.items():check(sha(b)==read('raw-execution-members.json')[n],'raw '+n)
 first=json.loads(raw['first-attempt/tool-result.json']);check(first['exit_code']==1 and first['link_commands']==first['observation_commands']==0,'first admission stop')
 check('AssertionError' in first['stderr'],'first assertion preserved')
 old_B=json.loads(raw['first-attempt/baseline.json'])
 with zipfile.ZipFile(io.BytesIO(raw['first-attempt/raw-inputs.zip'])) as q:
  old_inputs={n:q.read(n) for n in q.namelist()}
  check(set(old_inputs)==set(old_B['inputs']),'test-time input set')
  for n,b in old_inputs.items():check(sha(b)==old_B['inputs'][n],'test-time input '+n)
 diffs=[n for n,b in old_inputs.items() if b!=frozen[n]]
 check(diffs==['openspec/changes/poc-to-target-cutover/plan.md'],'only parallel plan input update')
 n=diffs[0]
 delta=''.join(difflib.unified_diff(old_inputs[n].decode().splitlines(True),frozen[n].decode().splitlines(True),fromfile='test-time plan.md',tofile='observer-time plan.md'))
 check(delta==raw['first-attempt/parallel-plan.diff'].decode(),'parallel plan diff')
 check(len(old_inputs)==27 and len(frozen)==30,'27 execution /30 final context inputs')
 pub_first=json.loads(raw['publication-first-attempt/tool-result.json']);check(pub_first['returncode']==1 and not pub_first['cleanup_performed'],'publication range correction record')
T=read('test-execution.json');I=read('inventory.json')
check(T==json.loads(raw['existing-tests/run.json']),'actual test copy')
check(T['rc']==0 and T['baseline_sha256']==T['baseline_sha256_after']==old_B['inputs'],'test RC/input stability')
names=re.findall(r'^test (\S+) \.\.\. ok$',raw['existing-tests/stdout.log'].decode(),re.M)
declared=[x['fn'] for g in I['tests']['integration_targets'].values() for x in g['tests']]
check(len(names)==len(set(names))==16 and set(names)==set(declared)==set(T['test_names']),'16 exact tests')
groups=T['test_groups'];check([(g['target'],g['reported_count']) for g in groups]==[('unit',0),('disk_backend',2),('e1_semantics',6),('fs_semantics',8),('doc',0)],'actual targets/counts')
stderr=raw['existing-tests/stderr.log'].decode()
for target in ['disk_backend','e1_semantics','fs_semantics']:check('Running tests/'+target+'.rs' in stderr,'actual integration binary '+target)
for k in ['RUSTC','RUSTDOC']:check('/stable-aarch64-apple-darwin/bin/' in T['env'][k],'pinned '+k)
check(T['argv'][-3:]==['--target','aarch64-apple-darwin','--offline'],'host target/offline')
C=read('observer-construction.json');commands=read('commands.json');obs=read('observations.json')
check(sha((E/'observer.rs').read_bytes())==C['source_sha256'],'final observer source')
check(C['actual_rlib_sha256']==T['rlib']['sha256']==read('link-output.json')['rlib_sha256'],'same actual rlib')
check(len(C['inputs'])==27 and all(B['inputs'][n]==h for n,h in C['inputs'].items()),'observer-time execution inputs')
check(len(commands)==15 and len(obs)==14,'15 final commands /14 cases')
check(commands[0]['label']=='link' and [c['label'] for c in commands[1:]]==[o['case'] for o in obs],'final command/case order')
for c in commands:
 check(c['returncode']==0 and c['inputs_stable'],'final RC/inputs '+c['label'])
 for suffix in ['stdout','stderr']:check(sha(raw['final-observer/'+c['label']+'.'+suffix])==c[suffix+'_sha256'],'command output '+c['label'])
for o in obs:check(json.loads(raw['final-observer/'+o['case']+'.stdout'])==o,'actual final case '+o['case'])
initial_c=json.loads(raw['initial-observer/observer-construction.json']);initial_cmd=json.loads(raw['initial-observer/commands.json']);initial_obs=json.loads(raw['initial-observer/observations.json'])
check(sha(raw['initial-observer/observer.rs'])==initial_c['source_sha256'],'initial source SHA')
check(len(initial_cmd)==14 and len(initial_obs)==13 and all(c['returncode']==0 and c['inputs_stable'] for c in initial_cmd),'initial 13-case results')
check(initial_obs==[o for o in obs if o['case']!='tree-file-content-root-confusion'],'initial repeats not new tests')
for c in initial_cmd:
 for suffix in ['stdout','stderr']:check(sha(raw['initial-observer/'+c['label']+'.'+suffix])==c[suffix+'_sha256'],'initial output '+c['label'])
o={x['case']:x for x in obs}
check(o['disk-valid']['writes']==0 and o['disk-valid']['returned_bytes']==3,'disk positive control')
check(o['disk-wrong-version']['accepted'] and o['disk-wrong-version']['version']==2,'version admitted')
check(o['disk-unclaimed']['accepted'] and o['disk-unclaimed']['claim']==0,'unclaimed admitted')
check(o['disk-trailing']['accepted'] and o['disk-trailing']['declared_used']==40,'tail admitted')
check(o['disk-used-over-bound']['declared_used']>o['disk-used-over-bound']['part_bytes'],'used clamp')
check(o['disk-mount-failure-claim']['claim0_after_error']==1 and o['disk-mount-failure-claim']['retry_part']==1,'bad mount consumes claim')
check(o['fs-rollback-known-error']['fs_current']==o['fs-rollback-known-error']['store_current']=='main' and o['fs-rollback-known-error']['next_write_copies_s1_only_into_main'],'rollback mixed view/write effect')
check(o['fs-rollback-unknown-error']['target_tip_zero'] and o['fs-rollback-unknown-error']['tree_still_previous'],'unknown target mixed view')
check(o['tree-blob-control']['silently_restores_older_root'] and o['tree-malformed-magic']['silently_restores_older_root'],'ambiguous blobs controls')
check(o['tree-invalid-path']['bootstrap_ok'] and not o['tree-invalid-path']['direct_read_ok'],'invalid path admitted')
check(o['tree-orphan']['direct_read_ok'] and not o['tree-orphan']['parent_exists'],'orphan admitted')
root=o['tree-file-content-root-confusion'];check(root['old_fs_tip_unchanged_before_reopen'] and root['reopened_root_is_failed_file_content_commit'] and root['old_base_lost'] and root['payload_dir_visible'],'legal file bytes become root')
budget=o['history-content-walk-boundary'];check(budget['full_revision_count']==131 and budget['bootstrap_backend_gets']==323 and budget['content_probes']==64,'content probes /full history')
for s in read('source-slices.json'):
 check(s['sha256']==B['inputs'][s['path']],'slice file SHA')
 check(s['text']=='\n'.join(frozen[s['path']].decode().splitlines()[s['start']-1:s['end']])+'\n','slice exact lines')
V=read('validation/execution.json');check(len(V['changes'])==5 and all(c['returncode']==0 for c in V['changes']),'five strict commands')
check(V['files_sha256_before']==V['files_sha256_after'],'strict inputs stable')
for c in V['changes']:
 check(raw['validation/'+c['stdout_file']]==(E/'validation'/c['stdout_file']).read_bytes(),'strict actual stdout')
 check(raw['validation/'+c['stderr_file']]==(E/'validation'/c['stderr_file']).read_bytes(),'strict actual stderr')
 check('--strict' in c['argv'] and '--no-interactive' in c['argv'],'strict flags')
tasks=0
for change in M['changes']:
 p=R/'openspec/changes'/change;check('PROPOSED' in (p/'proposal.md').read_text(),'proposed '+change)
 t=(p/'tasks.md').read_text();n=len(re.findall(r'^- \[ \]',t,re.M));check(n==5 and not re.search(r'^- \[[xX]\]',t,re.M),'unchecked '+change);tasks+=n
 for n in ['proposal.md','design.md','tasks.md','.openspec.yaml']:check(sha((p/n).read_bytes())==V['files_sha256_after'][str((p/n).relative_to(R))],'validated proposal unchanged')
report=(R/M['report']).read_text();check(len(re.findall(r'^\| L\d\d \|',report,re.M))==26,'26 clauses')
if current:
 def without_owned(n):
  b=(R/n).read_bytes()
  for op in P['operations']:
   if op['path']==n:check(b.count(op['block'].encode())==1,'owned insertion '+n);b=b.replace(op['block'].encode(),b'',1)
  return b
 for n,h in B['inputs'].items():check(sha(without_owned(n))==h,'current input '+n)
 for n,h in B['foreign_tracked'].items():check(sha(without_owned(n))==h,'foreign preserved '+n)
 for c in read('cleanup.json'):check(not pathlib.Path(c['path']).exists(),'owned cache removed '+c['path'])
print(json.dumps({'clauses':26,'final_inputs':len(frozen),'test_time_inputs':len(old_inputs),'actual_unique_tests':16,'actual_rlib_observations':14,'raw_members':len(raw),'source_slices':len(read('source-slices.json')),'strict_commands':5,'changes':len(M['changes']),'unchecked_tasks':tasks},ensure_ascii=False))
