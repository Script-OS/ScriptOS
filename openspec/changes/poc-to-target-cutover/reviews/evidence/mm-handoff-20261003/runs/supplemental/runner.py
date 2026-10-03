#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
root=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');ev=root/'target/os-review-20261003/mm-handoff-runs/supplemental';own=root/'target/mm-handoff-audit-owned-cargo';src='crates/sos-kernel/src/boot_generation.rs'
tests=[('boot_generation::tests::mm_start_waits_for_typed_pm_ready_then_arms_handoff_before_thread_ready',7902),('boot_generation::tests::production_committed_mm_canonical_handles_allow_runtime_buffers',18802),('boot_generation::tests::pager_ready_rejects_historical_mm_ready_after_real_d90',18224)]
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec='seconds').replace('+00:00','Z')
def sha(p):return hashlib.sha256((root/p).read_bytes()).hexdigest()
if not own.exists():raise SystemExit('refusing: expected reused dedicated target missing')
env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'})
pre={'utc':utc(),'expected_head':'1d2d4685bdfa3e247ba9655633e3e24a280a23a6','source_sha256':{src:sha(src),'crates/sos-kernel/Cargo.toml':sha('crates/sos-kernel/Cargo.toml'),'Cargo.lock':sha('Cargo.lock')},'target_reused':str(own),'declarations':[{'exact_name':n,'file':src,'fn_line':ln,'declaration':(root/src).read_text().splitlines()[ln-1].strip()} for n,ln in tests]}
(ev/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n');results=[]
for i,(name,line) in enumerate(tests,15):
 argv=['cargo','test','--locked','--offline','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import',name,'--','--exact','--test-threads=1'];start=utc();p=subprocess.run(argv,cwd=root,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();num=f'{i:02d}';(ev/f'{num}.stdout').write_bytes(p.stdout);(ev/f'{num}.stderr').write_bytes(p.stderr)
 r={'number':i,'argv':argv,'cwd':str(root),'env':{'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'exact_test':name,'source_file':src,'fn_line':line,'stdout_file':f'{num}.stdout','stderr_file':f'{num}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest()};(ev/f'{num}.json').write_text(json.dumps(r,indent=2)+'\n');results.append(r)
post={'utc':utc(),'source_sha256':{src:sha(src),'crates/sos-kernel/Cargo.toml':sha('crates/sos-kernel/Cargo.toml'),'Cargo.lock':sha('Cargo.lock')},'target_exists':own.exists()};(ev/'post-run.json').write_text(json.dumps(post,indent=2)+'\n');(ev/'commands.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps({'commands':results,'post':post},indent=2))
