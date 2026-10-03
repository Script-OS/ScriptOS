import datetime, hashlib, json, pathlib, subprocess
ROOT=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
OUT=ROOT/'target/os-review-20261003/lore-validation'
OPEN='/Users/lordcasser/Library/npm-global/bin/openspec'
CHANGES=['legacy-lore-fs-root-provenance','legacy-lore-rollback-publication','legacy-lore-tree-namespace-validation','legacy-lore-disk-mount-admission','poc-to-target-cutover']
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(path): return hashlib.sha256(path.read_bytes()).hexdigest()
tracked=[]
for name in CHANGES[:4]:
 d=ROOT/'openspec/changes'/name
 tracked += [d/x for x in ['proposal.md','design.md','tasks.md','.openspec.yaml']]
tracked += [ROOT/'openspec/changes/poc-to-target-cutover/.openspec.yaml',ROOT/'openspec/changes/poc-to-target-cutover/reviews/20261003-lore-store.md']
before={str(p.relative_to(ROOT)):sha(p) for p in tracked}
results=[]
for i,name in enumerate(CHANGES,1):
 argv=[OPEN,'validate',name,'--strict','--no-interactive']
 item={'name':name,'argv':argv,'cwd':str(ROOT),'started_utc':utc()}
 p=subprocess.run(argv,cwd=ROOT,text=True,capture_output=True)
 (OUT/f'{i:02d}-{name}.stdout.log').write_text(p.stdout)
 (OUT/f'{i:02d}-{name}.stderr.log').write_text(p.stderr)
 item.update({'ended_utc':utc(),'returncode':p.returncode,'stdout_file':f'{i:02d}-{name}.stdout.log','stderr_file':f'{i:02d}-{name}.stderr.log'})
 results.append(item)
after={str(p.relative_to(ROOT)):sha(p) for p in tracked}
new=[]
for name in CHANGES[:4]:
 proposal=(ROOT/'openspec/changes'/name/'proposal.md').read_text()
 tasks=(ROOT/'openspec/changes'/name/'tasks.md').read_text()
 checks=[ln for ln in tasks.splitlines() if ln.lstrip().startswith('- [')]
 new.append({'name':name,'proposed_marker':'PROPOSED' in proposal,'task_checkbox_lines':len(checks),'unchecked_tasks':sum(ln.lstrip().startswith('- [ ]') for ln in checks),'checked_tasks':sum(ln.lstrip().startswith('- [x]') or ln.lstrip().startswith('- [X]') for ln in checks)})
record={'cwd':str(ROOT),'openspec_executable':OPEN,'changes':results,'files_sha256_before':before,'files_sha256_after':after,'all_tracked_files_unchanged':before==after,'new_change_proposal_task_state':new,'tasks_unchecked_total':sum(x['unchecked_tasks'] for x in new),'tasks_checked_total':sum(x['checked_tasks'] for x in new)}
(OUT/'execution.json').write_text(json.dumps(record,ensure_ascii=False,indent=2)+'\n')
print(json.dumps({'returns':[{'name':x['name'],'returncode':x['returncode']} for x in results],'hashes_unchanged':record['all_tracked_files_unchanged'],'changes':new,'task_totals':[record['tasks_unchecked_total'],record['tasks_checked_total']]},ensure_ascii=False))
