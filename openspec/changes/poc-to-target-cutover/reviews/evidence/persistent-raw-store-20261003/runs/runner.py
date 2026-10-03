#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess,re,shutil
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');base=repo/'target/os-review-20261003';out=base/'persistent-raw-store-host-runs';inventory_path=base/'persistent-raw-store-inventory.json';inv=json.loads(inventory_path.read_text());cache=base/'persistent-raw-store-cargo'
inputs=[x['path'] for x in inv['physical_inputs']]+['Cargo.lock']
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
def state():return {x:sha(repo/x) for x in inputs}
if head()!=inv['baseline']['head']:raise SystemExit('HEAD does not match inventory baseline')
if cache.exists():raise SystemExit(f'owned cache exists; refusing: {cache}')
if any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit('raw output directory nonempty; refusing overwrite')
cargo=subprocess.check_output(['rustup','which','cargo','--toolchain','stable'],text=True).strip();rustc=subprocess.check_output(['rustup','which','rustc','--toolchain','stable'],text=True).strip();cargo_version=subprocess.check_output([cargo,'--version'],text=True).strip();rustc_version=subprocess.check_output([rustc,'--version'],text=True).strip()
base_sha=state();pre={'utc':utc(),'head':head(),'input_sha256':base_sha,'inventory_sha256':sha(inventory_path),'cargo':cargo,'cargo_version':cargo_version,'rustc':rustc,'rustc_version':rustc_version,'cache_path':str(cache),'cache_initially_absent':True,'inventory_groups':inv['available_targeted_test_groups']};(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
cmds=[
 ('01','shared',['-p','shared','--lib','--features','raw-store-format','raw_store::tests::'],71),
 ('02','shared',['-p','shared','--lib','--features','raw-store-format','raw_store_service::tests::'],17),
 ('03','shared',['-p','shared','--test','raw_store_authorization','--features','raw-store-format'],5),
 ('04','packaging',['-p','packaging','--lib','raw_store_image::tests::'],5),
 ('05','packaging',['-p','packaging','--test','raw_store_seed'],2),
 ('06','packaging',['-p','packaging','--bin','provision-raw-store','tests::'],1),
]
runs=[]
for num,pkg,args,expected in cmds:
 if head()!=pre['head'] or state()!=base_sha:
  d={'id':num,'status':'not_run','reason':'HEAD or input SHA changed before command'};runs.append(d);break
 argv=[cargo,'test','--locked','--offline',*args,'--','--nocapture','--test-threads=1'];env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(cache),'RUSTC':rustc,'RUST_MIN_STACK':'67108864'})
 start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();(out/f'{num}.stdout').write_bytes(p.stdout);(out/f'{num}.stderr').write_bytes(p.stderr)
 text=p.stdout.decode(errors='replace');lines=text.splitlines();running=[x for x in lines if x.startswith('running ')];testlines=[x for x in lines if x.startswith('test ') and not x.startswith('test result:')];results=[x for x in lines if x.startswith('test result:')]
 selected=sum(int(re.search(r'running (\d+) tests?',x).group(1)) for x in running if re.search(r'running (\d+) tests?',x));parsed=lambda pat:sum(int(re.search(pat,x).group(1)) for x in results if re.search(pat,x));bins=[x.strip().removeprefix('Running ').split(' (target/')[0] for x in p.stderr.decode(errors='replace').splitlines() if x.startswith('     Running ')]
 d={'id':num,'target':pkg,'expected_count':expected,'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache),'RUSTC':rustc,'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{num}.stdout','stderr_file':f'{num}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'cargo_binary_lines':bins,'running_lines':running,'result_lines':results,'test_names':[x.removeprefix('test ').rsplit(' ... ',1)[0] for x in testlines],'test_lines':testlines,'selected_count':selected,'passed_count':parsed(r'(\d+) passed;'),'failed_count':parsed(r'(\d+) failed;'),'ignored_count':parsed(r'(\d+) ignored;'),'filtered_count':parsed(r'(\d+) filtered out'),'input_sha256_after':state(),'head_after':head()}
 (out/f'{num}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(num,'rc',p.returncode,'selected',selected,'passed',d['passed_count'],'failed',d['failed_count'],'ignored',d['ignored_count'])
 if head()!=pre['head'] or state()!=base_sha:
  d['input_changed_after']=True;break
post={'utc':utc(),'head':head(),'input_sha256':state(),'cache_exists':cache.exists(),'cache_path':str(cache)};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'pre':'pre-run.json','post':'post-run.json','requested_commands':len(cmds),'executed_commands':len([x for x in runs if 'argv' in x]),'selected':sum(x.get('selected_count',0) for x in runs),'passed':sum(x.get('passed_count',0) for x in runs),'failed':sum(x.get('failed_count',0) for x in runs),'ignored':sum(x.get('ignored_count',0) for x in runs),'runs':runs};(out/'runner.json').write_text(json.dumps(summary,indent=2)+'\n')
# Remove only this invocation's cache, known absent at preflight.
if cache.exists():
 du=subprocess.run(['du','-sk',str(cache)],capture_output=True,text=True);cleanup_start=utc();rm=subprocess.run(['rm','-rf',str(cache)]);cleanup_end=utc();cleanup={'du_before_stdout':du.stdout,'du_before_stderr':du.stderr,'du_before_rc':du.returncode,'rm_argv':['rm','-rf',str(cache)],'rm_rc':rm.returncode,'cleanup_start_utc':cleanup_start,'cleanup_end_utc':cleanup_end,'absent_after':not cache.exists()}
else:cleanup={'cache_was_absent_at_cleanup':True,'absent_after':True,'cleanup_start_utc':utc(),'cleanup_end_utc':utc()}
(out/'cleanup.json').write_text(json.dumps(cleanup,indent=2)+'\n')
