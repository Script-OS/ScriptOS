#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess,re
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');base=repo/'target/os-review-20261003';out=base/'ipc-lifecycle-host-runs';selp=base/'ipc-lifecycle-root/selection.json';basep=base/'ipc-lifecycle-root/baseline.json';sel=json.loads(selp.read_text());baseline=json.loads(basep.read_text());cache=base/'ipc-lifecycle-cargo'
inputs=list(baseline['inputs'])+['target/os-review-20261003/ipc-lifecycle-root/selection.json','target/os-review-20261003/ipc-lifecycle-root/baseline.json','crates/shared/Cargo.toml','crates/shared/src/lib.rs','crates/runtime-native/Cargo.toml','crates/runtime-native/src/lib.rs','crates/sos-kernel/src/lib.rs']
inputs=list(dict.fromkeys(inputs))
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
def state():return {x:sha(repo/x) for x in inputs}
if head()!=sel['baseline']['head']:raise SystemExit('HEAD mismatch')
if cache.exists():raise SystemExit('owned cache unexpectedly exists')
if any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit('raw dir nonempty')
if len(sel['tests'])!=53:raise SystemExit('selection is not 53')
cargo=subprocess.check_output(['rustup','which','cargo','--toolchain','stable'],text=True).strip();rustc=subprocess.check_output(['rustup','which','rustc','--toolchain','stable'],text=True).strip();cv=subprocess.check_output([cargo,'--version'],text=True).strip();rv=subprocess.check_output([rustc,'--version'],text=True).strip();base_state=state()
pre={'utc':utc(),'head':head(),'input_sha256':base_state,'selection_sha256':sha(selp),'baseline_sha256':sha(basep),'cache':str(cache),'cache_initially_absent':True,'cargo':cargo,'cargo_version':cv,'rustc':rustc,'rustc_version':rv,'selection_count':len(sel['tests']),'not_run_overlap_count':len(sel['not_run']),'classification_counts':{'host_mechanism':52,'host_mechanism_fixture':1}};(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
runs=[];stopped=None
for i,t in enumerate(sel['tests'],1):
 if head()!=pre['head'] or state()!=base_state:stopped={'before':i,'reason':'HEAD or input SHA changed'};break
 filt=t['exact_filter'];argv=[cargo,'test','-p','sos-kernel','--lib','--features','c4-memory-import','--locked','--offline',filt,'--','--exact','--nocapture','--test-threads=1'];env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(cache),'RUSTC':rustc,'RUST_MIN_STACK':'67108864'});start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();n=f'{i:02d}';(out/f'{n}.stdout').write_bytes(p.stdout);(out/f'{n}.stderr').write_bytes(p.stderr)
 lines=p.stdout.decode(errors='replace').splitlines();running=[x for x in lines if x.startswith('running ')];testlines=[x for x in lines if x.startswith('test ') and not x.startswith('test result:')];results=[x for x in lines if x.startswith('test result:')];binary=[x.strip().removeprefix('Running ').split(' (target/')[0] for x in p.stderr.decode(errors='replace').splitlines() if x.startswith('     Running ')]
 selected=int('running 1 test' in running and any(x.startswith(f'test {filt} ...') for x in testlines));passed=int(selected==1 and any(x.startswith(f'test {filt} ... ok') for x in testlines) and any('1 passed; 0 failed' in x for x in results));failed=int(selected==1 and any(x.startswith(f'test {filt} ... FAILED') for x in testlines));ignored=sum(int(re.search(r'(\d+) ignored;',x).group(1)) for x in results if re.search(r'(\d+) ignored;',x))
 d={'number':i,'display_name':t['cargo_display_name'],'exact_filter':filt,'source':t['source'],'fn_line':t['fn_line'],'classification':t['classification'],'scope_note':t['scope_note'],'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache),'RUSTC':rustc,'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{n}.stdout','stderr_file':f'{n}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'binary_lines':binary,'running_lines':running,'test_lines':testlines,'result_lines':results,'selected_count':selected,'passed_count':passed,'failed_count':failed,'ignored_count':ignored,'input_sha256_after':state(),'head_after':head()}
 (out/f'{n}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(n,filt,'rc',p.returncode,'selected',selected,'passed',passed)
 if head()!=pre['head'] or state()!=base_state:stopped={'after':i,'reason':'HEAD or input SHA changed'};break
 if p.returncode!=0 or selected!=1 or passed!=1 or failed or ignored:stopped={'after':i,'reason':'nonzero RC, selection mismatch, failure, or ignored; stopped'};break
post={'utc':utc(),'head':head(),'input_sha256':state(),'cache':str(cache),'cache_exists':cache.exists()};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'pre':'pre-run.json','post':'post-run.json','requested':53,'executed':len(runs),'selected':sum(x['selected_count'] for x in runs),'passed':sum(x['passed_count'] for x in runs),'failed':sum(x['failed_count'] for x in runs),'ignored':sum(x['ignored_count'] for x in runs),'stopped':stopped,'classification_counts':{'host_mechanism':52,'host_mechanism_fixture':1},'not_run_overlap_count':19,'runs':runs};(out/'runner.json').write_text(json.dumps(summary,indent=2)+'\n')
if cache.exists():
 du=subprocess.run(['du','-sk',str(cache)],capture_output=True,text=True);t0=utc();rm=subprocess.run(['rm','-rf',str(cache)]);t1=utc();cleanup={'du_before_stdout':du.stdout,'du_before_stderr':du.stderr,'du_before_rc':du.returncode,'rm_argv':['rm','-rf',str(cache)],'rm_rc':rm.returncode,'start_utc':t0,'end_utc':t1,'absent_after':not cache.exists()}
else:cleanup={'du_before_stdout':'','du_before_stderr':'','du_before_rc':0,'rm_argv':None,'rm_rc':0,'start_utc':utc(),'end_utc':utc(),'absent_after':True}
(out/'cleanup.json').write_text(json.dumps(cleanup,indent=2)+'\n')
