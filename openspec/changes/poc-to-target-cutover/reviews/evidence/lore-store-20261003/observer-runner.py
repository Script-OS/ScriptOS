import pathlib,json,hashlib,subprocess,datetime
R=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');W=R/'target/os-review-20261003/lore-root'
B=json.loads((W/'baseline.json').read_text());T=json.loads((R/'target/os-review-20261003/lore-tests/run.json').read_text())
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def now():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def inputs():return {p:sha(R/p) for p in B['inputs']}
assert inputs()==B['inputs'];assert T['rc']==0
deps=R/'target/os-review-20261003/lore-cargo/aarch64-apple-darwin/debug/deps'
rlibs=list(deps.glob('liblore_store-*.rlib'));assert len(rlibs)==1
compiler='/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc'
exe=W/'observer';source=W/'observer.rs'
construction={'source_sha256':sha(source),'actual_rlib_path':str(rlibs[0]),'actual_rlib_sha256':sha(rlibs[0]),'inputs':B['inputs'],'runtime':'actual unchanged lore-store rlib; fixture SectorIo and injected FsStore errors; no guest/IPC/power-loss/Flush observation'}
(W/'observer-construction.json').write_text(json.dumps(construction,ensure_ascii=False,indent=2)+'\n')
commands=[];observations=[]
def run(label,argv):
 start=now();before=inputs();p=subprocess.run(argv,cwd=R,capture_output=True,text=True);end=now()
 (W/(label+'.stdout')).write_text(p.stdout);(W/(label+'.stderr')).write_text(p.stderr)
 commands.append({'label':label,'argv':argv,'cwd':str(R),'started_utc':start,'ended_utc':end,'returncode':p.returncode,'inputs_stable':before==inputs()==B['inputs'],'stdout_sha256':sha(W/(label+'.stdout')),'stderr_sha256':sha(W/(label+'.stderr'))})
 (W/'commands.json').write_text(json.dumps(commands,ensure_ascii=False,indent=2)+'\n')
 if p.returncode:print(p.stderr);raise SystemExit(p.returncode)
 return p.stdout
run('link',[compiler,'--edition=2021','--target','aarch64-apple-darwin',str(source),'--extern','lore_store='+str(rlibs[0]),'-L','dependency='+str(deps),'-o',str(exe)])
for case in ['disk-valid','disk-wrong-version','disk-unclaimed','disk-trailing','disk-used-over-bound','disk-mount-failure-claim','fs-rollback-known-error','fs-rollback-unknown-error','tree-blob-control','tree-malformed-magic','tree-invalid-path','tree-orphan','tree-file-content-root-confusion','history-content-walk-boundary']:
 observations.append(json.loads(run(case,[str(exe),case])))
 (W/'observations.json').write_text(json.dumps(observations,ensure_ascii=False,indent=2)+'\n')
print(json.dumps({'commands':len(commands),'observations':len(observations),'all_rc0':all(c['returncode']==0 for c in commands),'inputs_stable':inputs()==B['inputs']},ensure_ascii=False))
