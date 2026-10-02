#!/usr/bin/env python3
"""Serial host-only runner for existing Identity recovery/control-plane tests."""
from __future__ import annotations
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys

E=Path(__file__).resolve().parent
ROOT=E.parents[2]
OWNED=ROOT/'target/identity-recovery-audit-owned-cargo'
FEATURE_ENV={'CARGO_TARGET_DIR':str(OWNED),'RUST_MIN_STACK':'67108864'}
PREV=''

def utc(): return dt.datetime.now(dt.timezone.utc).isoformat(timespec='seconds')
def redact_env(env):
 out={}
 for k,v in sorted(env.items()):
  if k=='SCRIPTOS_FORMAL_IDENTITY_ELF': out[k]='<unset for all test commands>'
  elif any(s in k.upper() for s in ('TOKEN','SECRET','PASSWORD','CREDENTIAL','PRIVATE_KEY','API_KEY')): out[k]='<redacted>'
  else: out[k]=v
 return out

def source_paths():
 out={'Cargo.toml','Cargo.lock','crates/shared/Cargo.toml','crates/system-services/Cargo.toml','crates/packaging/Cargo.toml'}
 for crate in ['crates/shared/src','crates/system-services/src','crates/packaging/src']:
  out.update(str(p.relative_to(ROOT)) for p in (ROOT/crate).rglob('*.rs'))
 out.update([
 'crates/shared/tests/identity_user_record.rs','crates/shared/tests/identity_creation.rs','crates/shared/tests/identity_creation_history.rs','crates/shared/tests/identity_membership.rs','crates/shared/tests/identity_service.rs','crates/shared/tests/identity_boot.rs',
 'crates/system-services/tests/identity_recovery.rs','crates/system-services/tests/identity_authorization.rs','crates/system-services/src/identity_raw_tests.rs','crates/system-services/src/identity_runtime_tests.rs',
 'crates/packaging/tests/identity_creation_durable.rs','crates/packaging/tests/support/raw_store_mount.rs','crates/packaging/tests/support/raw_store_observe.rs','crates/packaging/tests/support/raw_store_write.rs','crates/packaging/src/identity_root_tests.rs'])
 return sorted(out)
def snapshots(paths): return {p:hashlib.sha256((ROOT/p).read_bytes()).hexdigest() for p in paths}
def run_check(label,argv,env):
 start=utc(); p=subprocess.run(argv,cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE); end=utc()
 (E/f'pre-{label}.stdout').write_bytes(p.stdout); (E/f'pre-{label}.stderr').write_bytes(p.stderr)
 return {'argv':argv,'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':f'pre-{label}.stdout','stderr_file':f'pre-{label}.stderr','stdout':p.stdout.decode(errors='replace'),'stderr':p.stderr.decode(errors='replace')}

# Ordered commands: every target/filter runs once, with no QEMU/cross execution.
COMMANDS=[]
for target in ['identity_user_record','identity_creation','identity_creation_history','identity_membership','identity_service','identity_boot']:
 COMMANDS.append((f'shared-{target}', ['cargo','test','-p','shared','--features','boot-handoff,raw-store-format','--test',target,'--','--nocapture']))
for target in ['identity_recovery','identity_authorization']:
 COMMANDS.append((f'system-services-{target}', ['cargo','test','-p','scriptos-system-services','--test',target,'--','--nocapture']))
COMMANDS.extend([
 ('system-services-lib-identity-raw',['cargo','test','-p','scriptos-system-services','--lib','identity_raw::tests::','--','--nocapture']),
 ('system-services-lib-identity-runtime',['cargo','test','-p','scriptos-system-services','--lib','identity_runtime::tests::','--','--nocapture']),
 ('packaging-identity-creation-durable',['cargo','test','-p','packaging','--test','identity_creation_durable','--','--nocapture']),
 ('packaging-lib-identity-root',['cargo','test','-p','packaging','--lib','identity_root::tests::','--','--nocapture']),
])

def main():
 initial_exists=OWNED.exists()
 pre={'recorded_utc':utc(),'root':str(ROOT),'expected_head':'0694fc2cfc95a65788c031801b1a4e7c557d3f28','owned_target':str(OWNED),'owned_target_initially_exists':initial_exists,'feature_env':FEATURE_ENV,'inherited_formal_elf_env_present':('SCRIPTOS_FORMAL_IDENTITY_ELF' in os.environ),'formal_elf_env_forced_unset_for_commands':True,'runner_environment_redacted':redact_env({**os.environ,**FEATURE_ENV, 'SCRIPTOS_FORMAL_IDENTITY_ELF':'<unset for all test commands>'}),'planned_commands':[{'id':n,'argv':a} for n,a in COMMANDS],'source_hash_paths':source_paths()}
 (E/'pre-run.stdout').write_text('OWNED_TARGET_EXISTS\n' if initial_exists else 'OWNED_TARGET_ABSENT\n')
 (E/'pre-run.stderr').write_text('')
 if initial_exists:
  (E/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n'); return 41
 env=os.environ.copy(); env.update(FEATURE_ENV); env.pop('SCRIPTOS_FORMAL_IDENTITY_ELF',None)
 checks=[('head',['git','rev-parse','HEAD']),('status',['git','status','--short']),('tracked-diff',['git','diff','--quiet']),('index-diff',['git','diff','--cached','--quiet']),('target-du',['du','-sk',str(ROOT/'target')]),('target-df',['df','-k',str(ROOT/'target')]),('rustc-version',['rustc','--version']),('cargo-version',['cargo','--version'])]
 pre['checks']=[run_check(n,a,env) for n,a in checks]
 pre['head']=next(c['stdout'].strip() for c in pre['checks'] if c['argv']==['git','rev-parse','HEAD'])
 pre['source_sha256_before']=snapshots(pre['source_hash_paths'])
 (E/'pre-run.json').write_text(json.dumps(pre,indent=2)+'\n')
 if pre['head']!=pre['expected_head'] or any(c['rc']!=0 for c in pre['checks']): return 42
 records=[]
 for ident,argv in COMMANDS:
  start=utc(); p=subprocess.run(argv,cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE); end=utc()
  so=f'{ident}.stdout'; se=f'{ident}.stderr'; (E/so).write_bytes(p.stdout); (E/se).write_bytes(p.stderr)
  txt=p.stdout.decode(errors='replace')
  observed=re.findall(r'(?m)^test (.+?) \.\.\. (ok|FAILED|ignored)$',txt)
  m=re.search(r'test result: .*?(\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out',txt)
  summary=dict(zip(['passed','failed','ignored','measured','filtered_out'],map(int,m.groups()))) if m else None
  prefix=ident+'::'
  executed=[prefix+n for n,state in observed if state in ('ok','FAILED')]
  ignored=[prefix+n for n,state in observed if state=='ignored']
  rec={'id':ident,'argv':argv,'command':shlex.join(argv),'env_overrides':FEATURE_ENV|{'SCRIPTOS_FORMAL_IDENTITY_ELF':'<unset>'},'inherited_environment_redacted':redact_env(env),'start_utc':start,'end_utc':end,'rc':p.returncode,'stdout_file':so,'stderr_file':se,'observed_test_names_and_status':[{"name":prefix+n,"status":s} for n,s in observed],'executed_test_names':executed,'ignored_test_names':ignored,'summary':summary}
  records.append(rec); (E/'commands.json').write_text(json.dumps(records,indent=2)+'\n')
  print(f'{ident}: rc={p.returncode} summary={summary}')
 after_sha=snapshots(pre['source_hash_paths'])
 post=[run_check('post-'+label,argv,env) for label,argv in [('head',['git','rev-parse','HEAD']),('status',['git','status','--short']),('tracked-diff',['git','diff','--quiet']),('index-diff',['git','diff','--cached','--quiet'])]]
 all_exec=[n for r in records for n in r['executed_test_names']]
 all_ignored=[n for r in records for n in r['ignored_test_names']]
 unique=list(dict.fromkeys(all_exec))
 # Remove only this runner's initially-absent target after preserving the post-run size.
 cleanup={'target':str(OWNED),'du_argv':['du','-sk',str(OWNED)],'start_utc':utc()}
 d=subprocess.run(cleanup['du_argv'],cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
 (E/'cleanup-du.stdout').write_bytes(d.stdout); (E/'cleanup-du.stderr').write_bytes(d.stderr)
 cleanup.update({'du_rc':d.returncode,'du_stdout_file':'cleanup-du.stdout','du_stderr_file':'cleanup-du.stderr','remove_start_utc':utc()})
 try: shutil.rmtree(OWNED); cleanup['remove_rc']=0; cleanup['remove_error']=None
 except Exception as exc: cleanup['remove_rc']=1; cleanup['remove_error']=repr(exc)
 cleanup['end_utc']=utc(); cleanup['exists_after']=OWNED.exists()
 final={'recorded_utc':utc(),'head_before':pre['head'],'head_after':post[0]['stdout'].strip(),'command_count':len(records),'all_commands_rc_zero':all(r['rc']==0 for r in records),'executed_test_count':len(all_exec),'unique_executed_test_count':len(unique),'unique_executed_test_names':unique,'ignored_test_count':len(all_ignored),'ignored_test_names':all_ignored,'summaries':[{'id':r['id'],'rc':r['rc'],'summary':r['summary']} for r in records],'source_sha256_before':pre['source_sha256_before'],'source_sha256_after':after_sha,'source_inputs_unchanged':pre['source_sha256_before']==after_sha,'post_checks':{c['argv'][-1] if c['argv'][0]=='git' else c['argv'][1]:{'rc':c['rc'],'stdout_file':c['stdout_file'],'stderr_file':c['stderr_file']} for c in post},'cleanup':cleanup,'scope_limit':'Existing host-only recovery/control-plane tests. No QEMU, guest, cross target, or external formal Identity ELF fixture executed.'}
 (E/'source-sha-after.json').write_text(json.dumps(after_sha,indent=2)+'\n')
 (E/'final.json').write_text(json.dumps(final,indent=2)+'\n')
 return 0 if final['all_commands_rc_zero'] else 1
if __name__=='__main__': raise SystemExit(main())
