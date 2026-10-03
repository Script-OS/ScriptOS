#!/usr/bin/env python3
import datetime,hashlib,json,os,pathlib,subprocess
root=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS');ev=root/'target/os-review-20261003/mm-handoff-runs/extension';own=root/'target/mm-handoff-audit-owned-cargo'
inputs=['crates/shared/src/boot_memory_import.rs','crates/sos-kernel/src/boot_generation.rs','crates/shared/Cargo.toml','crates/sos-kernel/Cargo.toml','Cargo.lock']
tests=[('shared','c4-memory-import','boot_memory_import::tests::',False),('sos-kernel','formal-c3,c4-memory-import','boot_generation::tests::mm_initialization_failure_is_bounded_nonterminal_diagnostic',True)]
def utc():return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec='seconds').replace('+00:00','Z')
def sha(p):return hashlib.sha256((root/p).read_bytes()).hexdigest()
if not own.exists():raise SystemExit('owned target missing; refusing')
env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'})
pre={'utc':utc(),'expected_head':'1d2d4685bdfa3e247ba9655633e3e24a280a23a6','target_reused':str(own),'source_sha256':{x:sha(x) for x in inputs},'toolchain':{'cargo':subprocess.check_output(['cargo','--version'],text=True).strip(),'rustc':subprocess.check_output(['rustc','--version'],text=True).strip()},'env_allowlist':{'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864','locked':True,'offline':True}}
(ev/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n');rs=[]
for i,(pkg,features,filter_,exact) in enumerate(tests,1):
 argv=['cargo','test','--locked','--offline','-p',pkg,'--lib','--features',features,filter_,'--','--test-threads=1']
 if exact:argv[-1:-1]=['--exact']
 start=utc();p=subprocess.run(argv,cwd=root,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE);end=utc();stem=f'{i:02d}'
 (ev/f'{stem}.stdout').write_bytes(p.stdout);(ev/f'{stem}.stderr').write_bytes(p.stderr)
 r={'number':i,'argv':argv,'package':pkg,'features':features,'filter':filter_,'exact':exact,'cwd':str(root),'env':{'CARGO_TARGET_DIR':str(own),'RUST_MIN_STACK':'67108864'},'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'{stem}.stdout','stderr_file':f'{stem}.stderr','stdout_sha256':hashlib.sha256(p.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(p.stderr).hexdigest()};(ev/f'{stem}.json').write_text(json.dumps(r,indent=2)+'\n');rs.append(r)
post={'utc':utc(),'source_sha256':{x:sha(x) for x in inputs},'target_exists':own.exists(),'disk_after':subprocess.check_output(['df','-h','target'],text=True).strip()};(ev/'post-run.json').write_text(json.dumps(post,indent=2)+'\n');(ev/'commands.json').write_text(json.dumps(rs,indent=2)+'\n');print(json.dumps({'commands':rs,'post':post},indent=2))
