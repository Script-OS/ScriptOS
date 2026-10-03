#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess,re,shutil
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');base=repo/'target/os-review-20261003';out=base/'block-data-plane-host-runs';inventory_path=base/'block-data-plane-inventory.json';inv=json.loads(inventory_path.read_text());cache=base/'block-data-plane-cargo';sources=list(inv['source_sha256'])+['Cargo.lock']
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
def state():return {f:sha(repo/f) for f in sources}
if head()!=inv['baseline_head']:raise SystemExit('HEAD differs from inventory baseline')
if cache.exists():raise SystemExit('owned Cargo target unexpectedly exists')
if any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit('output directory nonempty')
cargo=subprocess.check_output(['rustup','which','cargo','--toolchain','stable'],text=True).strip();rustc=subprocess.check_output(['rustup','which','rustc','--toolchain','stable'],text=True).strip();cv=subprocess.check_output([cargo,'--version'],text=True).strip();rv=subprocess.check_output([rustc,'--version'],text=True).strip();base_state=state()
pre={'utc':utc(),'head':head(),'inventory_sha256':sha(inventory_path),'source_sha256':base_state,'cargo':cargo,'cargo_version':cv,'rustc':rustc,'rustc_version':rv,'cache':str(cache),'cache_initially_absent':True,'groups':inv['targeted_test_group_suggestions']};(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
cmds=[
 ('01',['-p','scriptos-system-services','--lib','device_data::tests::'],10),
 ('02',['-p','scriptos-system-services','--bin','scriptos-block','tests::'],1),
 ('03',['-p','shared','--lib','block_service::tests::'],5),
 ('04',['-p','virtio-block-core','--lib','tests::'],8),
 ('05',['-p','virtio-mmio-core','--lib','tests::'],3),
 ('06',['-p','runtime-native','--lib','tests::typed_calls_round_trip_through_the_shared_decoder'],1),
 ('07',['-p','sos-kernel','--lib','tests::qemu_block_io_descriptor_budget_matches_policy_and_source_grant'],1),
 ('08',['-p','sos-kernel','--lib','tests::formal_block_'],4),
]
runs=[]
for num,args,expected in cmds:
 if head()!=pre['head'] or state()!=base_state:
  runs.append({'id':num,'status':'not_run','reason':'HEAD/source changed'});break
 argv=[cargo,'test','--locked','--offline',*args,'--','--nocapture','--test-threads=1'];env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(cache),'RUSTC':rustc,'RUST_MIN_STACK':'67108864'});start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();(out/f'{num}.stdout').write_bytes(p.stdout);(out/f'{num}.stderr').write_bytes(p.stderr)
 text=p.stdout.decode(errors='replace');lines=text.splitlines();running=[x for x in lines if x.startswith('running ')];testlines=[x for x in lines if x.startswith('test ') and not x.startswith('test result:')];results=[x for x in lines if x.startswith('test result:')];bins=[x.strip().removeprefix('Running ').split(' (target/')[0] for x in p.stderr.decode(errors='replace').splitlines() if x.startswith('     Running ')]
 selected=sum(int(re.search(r'running (\d+) tests?',x).group(1)) for x in running if re.search(r'running (\d+) tests?',x));metric=lambda pat:sum(int(re.search(pat,x).group(1)) for x in results if re.search(pat,x))
 d={'id':num,'expected_count':expected,'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache),'RUSTC':rustc,'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{num}.stdout','stderr_file':f'{num}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'cargo_binary_lines':bins,'running_lines':running,'test_names':[x.removeprefix('test ').rsplit(' ... ',1)[0] for x in testlines],'test_lines':testlines,'result_lines':results,'selected_count':selected,'passed_count':metric(r'(\d+) passed;'),'failed_count':metric(r'(\d+) failed;'),'ignored_count':metric(r'(\d+) ignored;'),'filtered_count':metric(r'(\d+) filtered out'),'source_sha256_after':state(),'head_after':head()}
 (out/f'{num}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(num,'rc',p.returncode,'selected',selected,'passed',d['passed_count'],'failed',d['failed_count'],'ignored',d['ignored_count'])
 if head()!=pre['head'] or state()!=base_state:break
post={'utc':utc(),'head':head(),'source_sha256':state(),'cache':str(cache),'cache_exists':cache.exists()};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'pre':'pre-run.json','post':'post-run.json','requested_groups':len(cmds),'executed_groups':len([x for x in runs if 'argv' in x]),'selected':sum(x.get('selected_count',0) for x in runs),'passed':sum(x.get('passed_count',0) for x in runs),'failed':sum(x.get('failed_count',0) for x in runs),'ignored':sum(x.get('ignored_count',0) for x in runs),'runs':runs};(out/'runner.json').write_text(json.dumps(summary,indent=2)+'\n')
# Per request, clean only this initially-absent target.
if cache.exists():
 du=subprocess.run(['du','-sk',str(cache)],capture_output=True,text=True);start=utc();rm=subprocess.run(['rm','-rf',str(cache)]);end=utc();cleanup={'du_before_stdout':du.stdout,'du_before_stderr':du.stderr,'du_before_rc':du.returncode,'rm_argv':['rm','-rf',str(cache)],'rm_rc':rm.returncode,'start_utc':start,'end_utc':end,'absent_after':not cache.exists()}
else:cleanup={'du_before_stdout':'','du_before_stderr':'','du_before_rc':0,'rm_argv':None,'rm_rc':0,'start_utc':utc(),'end_utc':utc(),'absent_after':True}
(out/'cleanup.json').write_text(json.dumps(cleanup,indent=2)+'\n')
