#!/usr/bin/env python3
"""Run the preselected package catalog/store host test scope serially."""
import datetime, hashlib, json, os, pathlib, subprocess
ROOT=pathlib.Path('/Users/lordcasser/workspace/projects/ScriptOS')
OUT=ROOT/'target/os-review-20261003/package-catalog-checks'
TARGET=ROOT/'target/package-catalog-audit-owned-cargo'
FILES=[
 'Cargo.lock','crates/shared/Cargo.toml','crates/shared/src/package_catalog_service.rs','crates/shared/src/bootstrap_catalog.rs','crates/shared/tests/package_catalog_service.rs','crates/shared/tests/package_boot.rs',
 'crates/system-services/Cargo.toml','crates/system-services/src/lib.rs','crates/system-services/src/package_catalog.rs','crates/system-services/src/package_catalog_tests.rs','crates/system-services/src/package_recovery.rs','crates/system-services/src/package_recovery_tests.rs','crates/system-services/src/package_runtime.rs','crates/system-services/src/package_runtime_tests.rs','crates/system-services/src/package_raw.rs','crates/system-services/src/package_raw_tests.rs','crates/system-services/src/package_raw_durable_tests.rs','crates/system-services/src/assembler_catalog.rs','crates/system-services/src/assembler_catalog_tests.rs',
 'crates/packaging/Cargo.toml','crates/packaging/tests/package_record.rs','crates/packaging/tests/package_object_storage.rs','crates/packaging/tests/package_publication.rs','crates/packaging/tests/package_publication_durable.rs','crates/packaging/tests/bootstrap_catalog.rs','crates/packaging/tests/machine_provenance.rs','crates/packaging/src/package_root.rs','crates/packaging/src/package_root_tests.rs'
]
COMMANDS=[
 ['cargo','test','-p','shared','--test','package_catalog_service','--','--nocapture'],
 ['cargo','test','-p','shared','--features','boot-handoff','--test','package_boot','--','--nocapture'],
 ['cargo','test','-p','scriptos-system-services','--lib','package_catalog::tests::','--','--nocapture'],
 ['cargo','test','-p','scriptos-system-services','--lib','package_recovery::tests::','--','--nocapture'],
 ['cargo','test','-p','scriptos-system-services','--lib','package_runtime::tests::','--','--nocapture'],
 ['cargo','test','-p','scriptos-system-services','--lib','package_raw::tests::','--','--nocapture'],
 ['cargo','test','-p','scriptos-system-services','--lib','assembler_catalog::tests::','--','--nocapture'],
 ['cargo','test','-p','packaging','--test','package_record','--','--nocapture'],
 ['cargo','test','-p','packaging','--test','package_object_storage','--','--nocapture'],
 ['cargo','test','-p','packaging','--test','package_publication','--','--nocapture'],
 ['cargo','test','-p','packaging','--test','package_publication_durable','--','--nocapture'],
 ['cargo','test','-p','packaging','--test','bootstrap_catalog','--','--nocapture'],
 ['cargo','test','-p','packaging','--test','machine_provenance','--','--nocapture'],
 ['cargo','test','-p','packaging','--lib','package_root::tests::','--','--nocapture'],
]
def utc(): return datetime.datetime.now(datetime.timezone.utc).isoformat()
def run(a,**kw): return subprocess.run(a,cwd=ROOT,text=True,capture_output=True,check=False,**kw)
def sha(path): return hashlib.sha256((ROOT/path).read_bytes()).hexdigest()
if TARGET.exists(): raise SystemExit(f'STOP: target exists: {TARGET}')
missing=[p for p in FILES if not (ROOT/p).is_file()]
if missing: raise SystemExit('STOP: source inventory missing files: '+', '.join(missing))
head=run(['git','rev-parse','HEAD']).stdout.strip()
if head!='df308280d5d9e5c08e8d55580a9713a83f95dcde': raise SystemExit('STOP: unexpected HEAD '+head)
rustc=run(['rustc','--version']).stdout.strip(); cargo=run(['cargo','--version']).stdout.strip()
env=os.environ.copy(); env['CARGO_TARGET_DIR']=str(TARGET); env['RUST_MIN_STACK']='67108864'
allow={k:env[k] for k in ('CARGO_TARGET_DIR','RUST_MIN_STACK','CARGO_HOME','RUSTUP_HOME','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS') if k in env}
status=run(['git','status','--porcelain','--untracked-files=no']).stdout
pre={'utc':utc(),'head':head,'rustc':rustc,'cargo':cargo,'tracked_status':status,'target':str(TARGET),'target_initial_absent':not TARGET.exists(),'source_sha256':{p:sha(p) for p in FILES},'commands':COMMANDS,'command_count':len(COMMANDS),'env_allowlist':allow,'feature_basis':{'shared.package_catalog_service':'unconditional target; package_catalog_service API available without optional feature','shared.package_boot':'source is gated by boot-handoff','system-services':'Cargo.toml activates package format, boot auth and raw store features transitively on shared; no added feature needed','packaging':'Cargo.toml activates machine-generation, raw-store-format, package-format on shared transitively'}}
(OUT/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
du=run(['du','-sk',str(TARGET)])
(OUT/'initial-target-du.stdout').write_text(du.stdout); (OUT/'initial-target-du.stderr').write_text(du.stderr)
(OUT/'initial-target-du.meta.json').write_text(json.dumps({'utc':utc(),'argv':['du','-sk',str(TARGET)],'rc':du.returncode,'target_initial_absent':True},indent=2)+'\n')
records=[]
for i,argv in enumerate(COMMANDS,1):
 start=utc(); r=subprocess.run(argv,cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=False); end=utc()
 stem=f'{i:02d}'; (OUT/f'{stem}.stdout').write_bytes(r.stdout); (OUT/f'{stem}.stderr').write_bytes(r.stderr)
 item={'index':i,'argv':argv,'cwd':str(ROOT),'env':allow,'utc_start':start,'utc_end':end,'rc':r.returncode,'stdout_file':stem+'.stdout','stderr_file':stem+'.stderr','stdout_sha256':hashlib.sha256(r.stdout).hexdigest(),'stderr_sha256':hashlib.sha256(r.stderr).hexdigest()}
 records.append(item); (OUT/f'{stem}.meta.json').write_text(json.dumps(item,indent=2)+'\n')
after_head=run(['git','rev-parse','HEAD']).stdout.strip(); after_status=run(['git','status','--porcelain','--untracked-files=no']).stdout
after={p:sha(p) for p in FILES}
final={'utc':utc(),'head_before':head,'head_after':after_head,'tracked_status_after':after_status,'source_sha256_before':pre['source_sha256'],'source_sha256_after':after,'source_sha256_unchanged':pre['source_sha256']==after,'command_count':len(records),'commands':records}
(OUT/'commands.json').write_text(json.dumps(records,indent=2)+'\n'); (OUT/'runner-final.json').write_text(json.dumps(final,indent=2)+'\n')
print(json.dumps({'head_before':head,'head_after':after_head,'command_count':len(records),'rcs':[r['rc'] for r in records],'evidence':str(OUT)},indent=2))
