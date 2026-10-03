#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess,re
repo=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');base=repo/'target/os-review-20261003';out=base/'audit-collection-host-runs';invp=base/'audit-collection-inventory.json';inv=json.loads(invp.read_text());cache=base/'audit-collection-cargo'
inputs=list(inv['input_sha256'])+['Cargo.toml','Cargo.lock','crates/shared/Cargo.toml','crates/runtime-native/Cargo.toml','crates/sos-kernel/Cargo.toml']
inputs=list(dict.fromkeys(inputs))
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def head():return subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
def state():return {f:sha(repo/f) for f in inputs}
if head()!=inv['baseline_head']:raise SystemExit('HEAD mismatch with inventory')
if cache.exists():raise SystemExit('owned cache exists; refusing')
if any(x.name!='runner.py' for x in out.iterdir()):raise SystemExit('raw directory nonempty')
cargo=subprocess.check_output(['rustup','which','cargo','--toolchain','stable'],text=True).strip();rustc=subprocess.check_output(['rustup','which','rustc','--toolchain','stable'],text=True).strip();cv=subprocess.check_output([cargo,'--version'],text=True).strip();rv=subprocess.check_output([rustc,'--version'],text=True).strip();base_state=state()
pre={'utc':utc(),'head':head(),'input_sha256':base_state,'inventory_sha256':sha(invp),'cache':str(cache),'cache_initially_absent':True,'cargo':cargo,'cargo_version':cv,'rustc':rustc,'rustc_version':rv,'ignored_overlap_declarations':[x for x in inv['test_declarations'] if x['classification'] in ('host_wait_mechanism_overlap','source_assertion')]};(out/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
# Run 11 module-filter declarations, then exact singles for the 31 remaining primary entries.
primary=[x for x in inv['test_declarations'] if x['classification'] not in ('host_wait_mechanism_overlap','source_assertion')]
mods={x['test_name'].split('::',1)[0] for x in primary}
expected_by_prefix={'audit_record':11,'system_boot':1,'kernel_abi':1,'trap':1,'invocation':23,'boot_generation_ledger':4,'capability':1}
commands=[('01','shared',['--lib','--features',''], 'audit_record::tests::',False,11)]
# Exact helper constructors.
def add_single(cid,pkg,name,features=''):
 return (cid,pkg,['--lib']+(['--features',features] if features else []),name,True,1)
commands += [add_single('02','shared','system_boot::tests::audit_initial_handles_and_spool_are_exact','boot-handoff'),add_single('03','shared','kernel_abi::tests::audit_stream_drain_has_one_exact_receive_shape'),add_single('04','runtime-native','trap::tests::audit_stream_calls_and_success_are_exact')]
for i,d in enumerate([x for x in primary if x['test_name'].startswith('invocation::tests::')],1):commands.append((f'inv-{i:02d}','sos-kernel',['--lib'],d['test_name'],True,1))
for i,d in enumerate([x for x in primary if x['test_name'].startswith('boot_generation_ledger::runtime_gate_tests::')],1):commands.append((f'ledger-{i:02d}','sos-kernel',['--lib'],d['test_name'],True,1))
commands.append(add_single('cap-01','sos-kernel','capability::tests::audit_stream_is_nontransferable_and_typed_terminal_only'))
# Verify exact planned declaration count before executing.
if len(primary)!=42 or len(commands)!=32:raise SystemExit(f'plan mismatch primary={len(primary)} commands={len(commands)}')
runs=[];stopped=None
for cid,pkg,args,filter_,exact,expected in commands:
 if head()!=pre['head'] or state()!=base_state:stopped={'before':cid,'reason':'HEAD/input changed'};break
 argv=[cargo,'test','--locked','--offline','-p',pkg,*args]
 if args==['--lib','--features','']:argv=['PLACEHOLDER']
 # Remove empty feature argument for the audit_record command.
 if cid=='01':argv=[cargo,'test','--locked','--offline','-p','shared','--lib',filter_,'--','--nocapture','--test-threads=1']
 else:
  argv += [filter_,'--']
  if exact:argv.append('--exact')
  argv += ['--nocapture','--test-threads=1']
 env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(cache),'RUSTC':rustc,'RUST_MIN_STACK':'67108864'});start=utc();p=subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();(out/f'{cid}.stdout').write_bytes(p.stdout);(out/f'{cid}.stderr').write_bytes(p.stderr)
 lines=p.stdout.decode(errors='replace').splitlines();running=[x for x in lines if x.startswith('running ')];tests=[x for x in lines if x.startswith('test ') and not x.startswith('test result:')];results=[x for x in lines if x.startswith('test result:')];bins=[x.strip().removeprefix('Running ').split(' (target/')[0] for x in p.stderr.decode(errors='replace').splitlines() if x.startswith('     Running ')]
 selected=sum(int(re.search(r'running (\d+) tests?',x).group(1)) for x in running if re.search(r'running (\d+) tests?',x));metric=lambda pat:sum(int(re.search(pat,x).group(1)) for x in results if re.search(pat,x));actual_names=[x.removeprefix('test ').rsplit(' ... ',1)[0] for x in tests]
 d={'id':cid,'package':pkg,'filter':filter_,'exact':exact,'expected_selected':expected,'cwd':str(repo),'argv':argv,'env':{'CARGO_TARGET_DIR':str(cache),'RUSTC':rustc,'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{cid}.stdout','stderr_file':f'{cid}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest(),'cargo_binary_lines':bins,'running_lines':running,'test_lines':tests,'test_names':actual_names,'result_lines':results,'selected_count':selected,'passed_count':metric(r'(\d+) passed;'),'failed_count':metric(r'(\d+) failed;'),'ignored_count':metric(r'(\d+) ignored;'),'filtered_count':metric(r'(\d+) filtered out'),'input_sha256_after':state(),'head_after':head()}
 (out/f'{cid}.json').write_text(json.dumps(d,indent=2)+'\n');runs.append(d);print(cid,pkg,filter_,'rc',p.returncode,'selected',selected,'passed',d['passed_count'],'failed',d['failed_count'])
 if head()!=pre['head'] or state()!=base_state:stopped={'after':cid,'reason':'HEAD/input changed'};break
 if p.returncode!=0 or selected!=expected or d['failed_count'] or d['ignored_count'] or d['passed_count']!=expected:stopped={'after':cid,'reason':'nonzero/count mismatch/failure/ignored; stop'};break
post={'utc':utc(),'head':head(),'input_sha256':state(),'cache_exists':cache.exists(),'cache':str(cache)};(out/'post-run.json').write_text(json.dumps(post,indent=2)+'\n')
summary={'pre':'pre-run.json','post':'post-run.json','requested_primary_tests':42,'executed_commands':len(runs),'selected':sum(x['selected_count'] for x in runs),'passed':sum(x['passed_count'] for x in runs),'failed':sum(x['failed_count'] for x in runs),'ignored':sum(x['ignored_count'] for x in runs),'stopped':stopped,'runs':runs};(out/'runner.json').write_text(json.dumps(summary,indent=2)+'\n')
# Cache was verified absent before run; record then remove only this owned directory.
if cache.exists():
 du=subprocess.run(['du','-sk',str(cache)],capture_output=True,text=True);t0=utc();rm=subprocess.run(['rm','-rf',str(cache)]);t1=utc();cleanup={'du_before_stdout':du.stdout,'du_before_stderr':du.stderr,'du_before_rc':du.returncode,'rm_argv':['rm','-rf',str(cache)],'rm_rc':rm.returncode,'start_utc':t0,'end_utc':t1,'absent_after':not cache.exists()}
else:cleanup={'du_before_stdout':'','du_before_stderr':'','du_before_rc':0,'rm_argv':None,'rm_rc':0,'start_utc':utc(),'end_utc':utc(),'absent_after':True}
(out/'cleanup.json').write_text(json.dumps(cleanup,indent=2)+'\n')
