"""Read-only evidence verifier; does not build, start a guest, or send traffic."""
import hashlib,json,pathlib,re,sys,zipfile
E=pathlib.Path(__file__).resolve().parent;ROOT=E.parents[5]
def sha(b):return hashlib.sha256(b).hexdigest()
manifest=json.loads((E/'manifest.json').read_text())
for name,r in manifest['files'].items():
 b=(E/name).read_bytes();assert len(b)==r['bytes'] and sha(b)==r['sha256'],name
with zipfile.ZipFile(E/'checks.zip') as checks,zipfile.ZipFile(E/'inputs.zip') as inputs,zipfile.ZipFile(E/'artifacts.zip') as artifacts:
 j=lambda n:json.loads(checks.read(n))
 idx=j('input-index.json');commands=j('commands.json');census=j('test-census.json');scope=j('scope.json');arts=j('artifacts.json');luna=j('luna-inventory.json')
 assert len(idx['inputs'])==164 and sum(r['source_or_build_input'] for r in idx['inputs'])==150 and len(idx['path_manifests'])==7
 assert sorted(inputs.namelist())==sorted(r['path'] for r in idx['inputs'])
 for r in idx['inputs']:
  b=inputs.read(r['path']);assert sha(b)==r['sha256'] and len(b)==r['bytes'],r['path']
 assert idx['dirty_source_inputs']==['crates/sos-services/src/bin/service_net.rs','crates/sos-services/src/net_state.rs','crates/sos-services/tests/net_state.rs']
 lookup={r['path']:r for r in idx['inputs']}
 for p,r in luna['files'].items():assert lookup[p]['sha256']==r['sha256_worktree']==luna['capture_end']['files'][p],p
 assert len(commands)==8 and all(r['rc']==0 and not r['before_drift'] and not r['after_drift'] for r in commands)
 text=checks.read('04-original-helper-tests.stdout').decode();names=re.findall(r'^test (\S+) \.\.\. ok$',text,re.M)
 assert names==census['original_tests'] and len(names)==len(set(names))==2
 assert 'test result: ok. 2 passed; 0 failed; 0 ignored;' in text
 source=inputs.read('crates/sos-services/tests/net_state.rs').decode()
 assert '#[path = "../src/net_state.rs"]' in source
 assert set(names)==set(re.findall(r'#\[test\]\s*fn\s+(\w+)\s*\(',source))
 assert commands[2]['argv'][3]=='crates/sos-services/tests/net_state.rs' and '--extern' in commands[2]['argv']
 build=commands[4]['argv'];assert build[build.index('--config')+1]=='crates/sos-services/.cargo/config.toml'
 assert build[build.index('--bin')+1]=='service-net' and '--release' in build and 'riscv64gc-unknown-none-elf' in build
 cfg=inputs.read('crates/sos-services/.cargo/config.toml').decode();assert '--oformat=binary' in cfg and 'opt-level=2' in cfg
 rec=arts['service_net_flat_image'];b=artifacts.read(rec['archive_member'])
 assert rec['archived'] and len(b)==rec['bytes']==19256 and sha(b)==rec['sha256'] and not b.startswith(b'\x7fELF')
 assert not arts['net_rlib']['archived'] and not arts['helper_test_binary']['archived']
 strict=[r for r in commands if '-strict-' in r['name']];assert len(strict)==3 and all('--strict' in r['argv'] for r in strict)
 tasks=inputs.read('openspec/changes/legacy-net-dma-state-retention/tasks.md').decode()
 assert len(re.findall(r'^- \[x\]',tasks,re.M))==4 and len(re.findall(r'^- \[ \]',tasks,re.M))==1
 assert re.search(r'^- \[ \] 1\.4 ',tasks,re.M)
 assert scope['item_count']==18 and scope['new_findings']==0 and scope['qemu_runs']==scope['signing_runs']==scope['socket_runs']==scope['net_lib_test_runs']==0
 assert scope['source_repair_uncommitted'] and not scope['product_edits_by_this_audit']
pub=json.loads((E/'publication.json').read_text());report=next(iter(pub['owned_documents']))
for p,r in pub['owned_documents'].items():assert sha((ROOT/p).read_bytes())==r['sha256'],p
text=(ROOT/report).read_text();assert re.findall(r'^\| (NR\d\d) \|',text,re.M)==['NR%02d'%n for n in range(1,19)]
for href in re.findall(r'\[[^\]]*\]\(([^)]+)\)',text):
 if '://' not in href and not href.startswith('#'):assert ((ROOT/report).parent/href.split('#',1)[0]).resolve().exists(),href
cleanup=json.loads((E/'cleanup.json').read_text());assert cleanup['absent_after'] and cleanup['archive_verified_before_cleanup'] and not cleanup['other_targets_deleted']
result={'archive_valid':True,'review_items':18,'original_tests':2,'actual_commands':8,'strict_passes':3,'flat_service_image_archived':True,'qemu_runs':0,'owned_cache_bytes_deleted':cleanup['owned_cache_bytes'],'owned_helper_binary_bytes_deleted':cleanup['owned_test_bytes']}
if '--current' in sys.argv:
 drift=[];own_nav=[]
 for r in idx['inputs']:
  p=ROOT/r['path'];current=sha(p.read_bytes()) if p.is_file() else None
  if current==r['sha256']:continue
  nav=pub['navigation'].get(r['path'])
  if nav and r['sha256']==nav['working_before_sha256'] and current==nav['working_after_sha256']:
   own_nav.append(r['path'])
  else:drift.append({'path':r['path'],'frozen':r['sha256'],'current':current})
 result.update(current_input_drift_excluding_exact_own_navigation=drift,exact_owned_navigation_changed_since_freeze=own_nav,current_drift_does_not_invalidate_frozen_runs=True)
print(json.dumps(result,ensure_ascii=False,indent=2))
