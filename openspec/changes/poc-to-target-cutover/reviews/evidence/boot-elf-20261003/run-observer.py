import datetime,hashlib,json,os,pathlib,re,subprocess,time,tomllib
T=pathlib.Path(__file__).resolve().parent; R=T.parents[2]; H=T.parent/'boot-elf-host'; O=T/'observations'; O.mkdir(exist_ok=True)
sha=lambda b:hashlib.sha256(b).hexdigest()
B=json.loads((T/'baseline.json').read_text())
def check():return [p for p,h in B['inputs'].items() if sha((R/p).read_bytes())!=h]
assert not check()
env=os.environ.copy();env.update({'CARGO_TARGET_DIR':str(T.parent/'boot-elf-cargo'),'CARGO_NET_OFFLINE':'true','CARGO_TERM_COLOR':'never','SCRIPTOS_BOOT_ELF_OBSERVATIONS':str(O)})
cmd=['/Users/lordcasser/.cargo/bin/rustup','run','stable','cargo','test','--manifest-path',str(H/'Cargo.toml'),'--locked','--offline','--target','aarch64-apple-darwin','--lib','audit_observer::observe_original_boot_elf_producers','--','--nocapture','--test-threads=1']
attempt=len(list(T.glob('observer-run-*.json')))+1; stem='observer-run-'+str(attempt)
meta={'argv':cmd,'environment':{k:env[k] for k in ['CARGO_TARGET_DIR','CARGO_NET_OFFLINE','CARGO_TERM_COLOR','SCRIPTOS_BOOT_ELF_OBSERVATIONS']},'cwd':str(R),'inputs_before':B['inputs'],'observer_sha256':sha((T/'observer.rs').read_bytes()),'harness_before':{p:sha((H/p).read_bytes()) for p in ['Cargo.toml','Cargo.lock','src/lib.rs']},'started_utc':datetime.datetime.now(datetime.timezone.utc).isoformat()}
t=time.monotonic();p=subprocess.run(cmd,cwd=R,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
meta.update({'finished_utc':datetime.datetime.now(datetime.timezone.utc).isoformat(),'elapsed_seconds':time.monotonic()-t,'returncode':p.returncode,'changed_inputs':check(),'stdout_sha256':sha(p.stdout),'stderr_sha256':sha(p.stderr)})
meta['harness_after']={p:sha((H/p).read_bytes()) for p in ['Cargo.toml','Cargo.lock','src/lib.rs']};assert meta['harness_before']==meta['harness_after'];assert not meta['changed_inputs']
(T/(stem+'.stdout')).write_bytes(p.stdout);(T/(stem+'.stderr')).write_bytes(p.stderr);(T/(stem+'.json')).write_text(json.dumps(meta,indent=2)+'\n')
if p.returncode==0:
 results=[json.loads(raw) for raw in re.findall(r'OBS (\{[^\n]+\})',p.stdout.decode())]
 for a in results:a['root_kernel_abi_revision']=int.from_bytes((O/(a['case']+'.plan')).read_bytes()[20:24],'little') if a['accepted'] and not a['kernel'] else None
 (T/'observations.json').write_text(json.dumps(results,indent=2)+'\n')
 (T/'observation-files.json').write_text(json.dumps({p.name:sha(p.read_bytes()) for p in sorted(O.iterdir())},indent=2)+'\n')
print(json.dumps({'attempt':attempt,'returncode':p.returncode,'source_inputs_unchanged':not meta['changed_inputs']}))
raise SystemExit(p.returncode)
