import hashlib,json,pathlib,shutil,subprocess,zipfile,datetime
R=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');W=R/'target/os-review-20261003/lore-root'
E=R/'openspec/changes/poc-to-target-cutover/reviews/evidence/lore-store-20261003';E.mkdir(parents=True,exist_ok=True)
def sha(b):return hashlib.sha256(b).hexdigest()
def dump(p,o):p.write_text(json.dumps(o,ensure_ascii=False,indent=2)+'\n')
B=json.loads((W/'baseline.json').read_text());assert subprocess.check_output(['git','rev-parse','HEAD'],cwd=R,text=True).strip()==B['head']
assert not subprocess.check_output(['git','diff','--cached','--name-only'],cwd=R).strip()
changes=['legacy-lore-fs-root-provenance','legacy-lore-rollback-publication','legacy-lore-tree-namespace-validation','legacy-lore-disk-mount-admission']
rows=''.join('| [`'+c+'/`]('+c+'/proposal.md) | '+t+' | PROPOSED；retained库P2立项，未修改实现，不代签正式RawStore/VFS。 |\n' for c,t in zip(changes,['lorefs恢复根的成功发布身份','lorefs回滚先验证根再切换','lorefs恢复树路径与父目录闭包','旧lore磁盘完整准入后落claim']))
nav='[Lore-store内容/树根/旧磁盘逐项审计](poc-to-target-cutover/reviews/20261003-lore-store.md)核对26项，确认根身份、rollback发布顺序、树namespace与旧磁盘准入四项P2，分别立项未实施。16项既有tests一次通过，14个真实rlib现状观察保全；不证明guest/掉电或正式VFS/RawStore，DiskBackend仍退役，C5 apply未开。\n\n'
plan='**当前独立审计（2026-10-03，lore-store）**：按E1/E2/FS与STORE-1退役边界核对26项。[报告与证据](reviews/20261003-lore-store.md)确认根身份、rollback发布顺序、树namespace及旧磁盘准入四项P2，分别PROPOSED未实施。16项既有tests一次通过，14个真实rlib观察仅证明retained库；初次并行plan更新中止与后续执行分开保全，旧DiskBackend不回生产。未改OS实现/原tasks/权威正文，正式VFS/RawStore与普通/app/deps及C5 apply门不变。\n\n'
ops=[{'path':'openspec/changes/README.md','prefix':'| [`legacy-workspace-dynamic-slot-selection/`]','block':rows},{'path':'openspec/changes/README.md','prefix':'[Workspace创建/focus/membership逐项审计]','block':nav},{'path':'openspec/changes/poc-to-target-cutover/plan.md','prefix':'**当前独立审计（2026-10-03，workspace）**','block':plan}]
def normalize(p):
 s=(R/p).read_text()
 for op in ops:
  if op['path']==p and op['block'] in s:assert s.count(op['block'])==1;s=s.replace(op['block'],'',1)
 return s.encode()
def insert(s,op):
 if op['block'] in s:assert s.count(op['block'])==1;return s
 assert s.count(op['prefix'])==1;return s.replace(op['prefix'],op['block']+op['prefix'],1)
for p,h in B['inputs'].items():assert sha(normalize(p))==h,p
for p,h in B['foreign_tracked'].items():assert sha(normalize(p))==h,p
candidates={}
for path in sorted({o['path'] for o in ops}):
 p=R/path;s=p.read_text();head=subprocess.check_output(['git','show',B['head']+':'+path],cwd=R).decode()
 for op in ops:
  if op['path']==path:s=insert(s,op);head=insert(head,op)
 p.write_text(s);candidate=W/(p.name+'.index-candidate');candidate.write_text(head)
 candidates[path]={'sha256':sha(head.encode()),'candidate_path':str(candidate)}
for path,digest in B['foreign_tracked'].items():
 b=(R/path).read_text()
 for op in ops:
  if op['path']==path:assert b.count(op['block'])==1;b=b.replace(op['block'],'',1)
 assert sha(b.encode())==digest,path
dump(E/'publication.json',{'base_head':B['head'],'operations':ops,'candidates':candidates,'foreign_tracked_preserved':list(B['foreign_tracked']),'candidate_rule':'Git HEAD plus exact owned insertions only; parallel worktree edits excluded'})
for n in ['baseline.json','raw-inputs.zip','inventory.json','observer.rs','observer-construction.json','observations.json','commands.json']:
 shutil.copyfile(W/n,E/n)
shutil.copyfile(W/'observe.py',E/'observer-runner.py')
shutil.copyfile(R/'target/os-review-20261003/lore-tests/run.json',E/'test-execution.json')
V=R/'target/os-review-20261003/lore-validation';shutil.copytree(V,E/'validation',dirs_exist_ok=True)
raw={}
for folder,prefix in [(R/'target/os-review-20261003/lore-tests','existing-tests'),(V,'validation'),(W/'first-attempt','first-attempt'),(W/'initial-observer','initial-observer'),(W/'publication-first-attempt','publication-first-attempt')]:
 for p in sorted(folder.rglob('*')):
  if p.is_file():raw[prefix+'/'+str(p.relative_to(folder))]=p.read_bytes()
for p in sorted(W.iterdir()):
 if p.suffix in ['.stdout','.stderr']:raw['final-observer/'+p.name]=p.read_bytes()
with zipfile.ZipFile(E/'raw-execution.zip','w',zipfile.ZIP_DEFLATED) as z:
 for n,b in raw.items():z.writestr(n,b)
dump(E/'raw-execution-members.json',{n:sha(b) for n,b in raw.items()})
source_ranges={
 'crates/lore-store/src/lib.rs':[(1,39)],
 'crates/lore-store/src/object.rs':[(1,104)],
 'crates/lore-store/src/chunker.rs':[(1,97)],
 'crates/lore-store/src/store.rs':[(1,18),(19,40),(119,157),(158,199),(201,235),(237,265),(266,303)],
 'crates/lore-store/src/backend.rs':[(1,60),(72,111),(119,173),(175,270),(272,330),(336,357),(362,405),(444,497)],
 'crates/lore-store/src/fs.rs':[(1,58),(117,164),(173,213),(215,239),(240,257),(260,325),(328,370),(374,413),(420,451),(453,520),(522,573),(577,602),(610,657),(658,670)],
 'crates/sos-services/src/bin/service_vfs.rs':[(174,232),(234,270),(276,335)],
 'docs/architecture/storage/persistent-raw-store.md':[(1238,1243)],
 'docs/architecture/storage/hivebase-layout.md':[(1,28)],
 'docs/architecture/system-services/filesystem-and-namespace.md':[(1,5),(85,94)],
 'openspec/changes/poc-to-target-cutover/plan.md':[(7199,7222)]}
slices=[]
with zipfile.ZipFile(E/'raw-inputs.zip') as z:
 for f,ranges in source_ranges.items():
  text=z.read(f).decode().splitlines()
  for a,b in ranges:assert b<=len(text);slices.append({'path':f,'start':a,'end':b,'sha256':B['inputs'][f],'text':'\n'.join(text[a-1:b])+'\n'})
dump(E/'source-slices.json',slices)
exe=W/'observer';C=json.loads((W/'observer-construction.json').read_text())
dump(E/'link-output.json',{'binary_path':str(exe),'binary_sha256':sha(exe.read_bytes()),'binary_bytes':exe.stat().st_size,'rlib_sha256':C['actual_rlib_sha256'],'observer_source_sha256':C['source_sha256'],'no_binary_kept_after_owned_cleanup':True})
cleanup=[]
for p in [R/'target/os-review-20261003/lore-cargo',exe]:
 assert p.exists();size=sum(q.stat().st_size for q in p.rglob('*') if q.is_file()) if p.is_dir() else p.stat().st_size
 cleanup.append({'path':str(p),'bytes_before':size,'removed_utc':datetime.datetime.now(datetime.timezone.utc).isoformat()})
 if p.is_dir():shutil.rmtree(p)
 else:p.unlink()
 assert not p.exists()
dump(E/'cleanup.json',cleanup)
print(json.dumps({'evidence':str(E),'raw_members':len(raw),'source_slices':len(slices),'cleanup_bytes':sum(c['bytes_before'] for c in cleanup),'foreign_preserved':len(B['foreign_tracked'])},ensure_ascii=False))
