#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
root=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS'); ev=root/'target/os-review-20261003/mm-core-runs'; harness=root/'target/os-review-20261003/mm-core-harness'; own=root/'target/mm-core-audit-owned-cargo'
inputs=['target/os-review-20261003/mm-core-harness/Cargo.toml','target/os-review-20261003/mm-core-harness/src/lib.rs','target/os-review-20261003/mm-core-harness/src/main.rs','target/os-review-20261003/mm-core-harness/Cargo.lock','crates/system-services/src/mm_core.rs','crates/system-services/Cargo.toml','crates/layout-core/Cargo.toml','crates/layout-core/src/lib.rs','crates/sos-kernel/src/fault.rs','crates/sos-kernel/Cargo.toml','Cargo.lock']
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec='seconds').replace('+00:00','Z')
def digest(p):
 q=root/p
 return hashlib.sha256(q.read_bytes()).hexdigest() if q.exists() else None
def hashes():return {p:digest(p) for p in inputs}
if own.exists():raise SystemExit('refusing: dedicated target unexpectedly exists')
env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'})
pre={'utc':utc(),'expected_head':'unchanged current checkout; baseline not re-read via Git per instruction','target_absent':True,'disk_before':subprocess.check_output(['df','-h','target'],text=True).strip(),'source_sha256_before':hashes(),'toolchain':{'cargo':subprocess.check_output(['cargo','--version'],text=True).strip(),'rustc':subprocess.check_output(['rustc','--version'],text=True).strip()},'environment_allowlist':{'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864','offline':True,'locked_for_builds':True}}
(ev/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
cmds=[
 ['cargo','generate-lockfile','--offline','--manifest-path',str(harness/'Cargo.toml')],
 ['cargo','test','--locked','--offline','--manifest-path',str(harness/'Cargo.toml'),'--lib','mm_core::tests::','--','--test-threads=1'],
 ['cargo','run','--locked','--offline','--manifest-path',str(harness/'Cargo.toml')],
 ['cargo','run','--release','--locked','--offline','--manifest-path',str(harness/'Cargo.toml')],
 ['cargo','test','--locked','--offline','-p','sos-kernel','--lib','--features','formal-c3,c4-memory-import','fault::tests::mm_stack_growth_plan_and_kernel_zero_install_form_one_host_closed_loop','--','--exact','--test-threads=1'],
]
records=[]
for i,argv in enumerate(cmds,1):
 start=utc();p=subprocess.run(argv,cwd=root,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();n=f'{i:02d}';(ev/f'{n}.stdout').write_bytes(p.stdout);(ev/f'{n}.stderr').write_bytes(p.stderr)
 r={'number':i,'argv':argv,'cwd':str(root),'env':{'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{n}.stdout','stderr_file':f'{n}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest()};(ev/f'{n}.json').write_text(json.dumps(r,indent=2)+'\n');records.append(r)
post={'utc':utc(),'source_sha256_after':hashes(),'target_exists':own.exists(),'disk_after':subprocess.check_output(['df','-h','target'],text=True).strip(),'root_lock_unchanged':digest('Cargo.lock')==pre['source_sha256_before']['Cargo.lock']}
(ev/'post-run.json').write_text(json.dumps(post,indent=2)+'\n');(ev/'commands.json').write_text(json.dumps(records,indent=2)+'\n');print(json.dumps({'commands':records,'post':post},indent=2))
